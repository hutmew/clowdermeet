import { useEffect, useState } from "react";
import type { JoinResponse } from "../../generated/protocol";
import type { EndReason } from "../../media";
import { useSay } from "../parts/Toast";
import { Files, useRecordings } from "../records/Recordings";
import { RecordsView } from "../records/RecordsView";
import { EndedView } from "./EndedView";

type Props = { join: JoinResponse; reason: EndReason; onRejoin: () => void };

/** After the call: why it is over, and the recordings, also on a page of their own. */
export function Ended({ join, reason, onRejoin }: Props) {
  const listing = useRecordings({ roomId: join.room_id, session: join.session_token, role: join.role });
  const [showsRecords, openRecords] = useRecordsPage();
  const say = useSay();
  useEffect(() => {
    // Each of the two pages begins at its top, without a notice that belonged to the page before.
    document.getElementById("root")?.scrollTo(0, 0);
    say("");
  }, [showsRecords, say]);

  if (showsRecords && listing) {
    return (
      <RecordsView
        title={join.room_title}
        files={<Files listing={listing} />}
        onBack={() => window.history.back()}
      />
    );
  }
  return (
    <EndedView
      title={join.room_title}
      reason={reason}
      onRejoin={onRejoin}
      onOpenRecords={listing ? openRecords : undefined}
      files={listing && <Files listing={listing} titled />}
    />
  );
}

/** A step in the browser's history, so that its Back button leads from there to here and not out of the app. */
function useRecordsPage(): [boolean, () => void] {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    // After a reload of that page the history still says so, but the person has been in the call since.
    const { records, ...state } = (window.history.state ?? {}) as { records?: true };
    if (records) window.history.replaceState(state, "");
    const follow = () => setOpen(Boolean((window.history.state as { records?: true } | null)?.records));
    window.addEventListener("popstate", follow);
    return () => window.removeEventListener("popstate", follow);
  }, []);
  return [
    open,
    () => {
      window.history.pushState({ ...window.history.state, records: true }, "");
      setOpen(true);
    },
  ];
}
