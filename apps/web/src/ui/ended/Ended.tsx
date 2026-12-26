import { useEffect, useState, type ComponentProps } from "react";
import type { JoinResponse, RecordingAccess, Role } from "../../generated/protocol";
import type { EndReason } from "../../media";
import { useSay } from "../parts/Toast";
import { Files, useRecordings } from "../records/Recordings";
import { RecordsView } from "../records/RecordsView";
import { EndedView } from "./EndedView";

/** How the call ended, and how it stood with this person until then. */
export type Ending = {
  reason: EndReason;
  role: Role;
  access: RecordingAccess;
  /** Name of the account, if they were logged in. */
  loggedInAs: string | null;
};

type Props = { join: JoinResponse; ending: Ending; onRejoin: () => void };

/** After the call: why it is over, and what can be done now. */
export function Ended({ join, ending, onRejoin }: Props) {
  const { reason, loggedInAs } = ending;
  const page = { title: join.room_title, reason, onRejoin, home: loggedInAs !== null };
  // The recordings went with the place in the meeting, so nobody asks for them.
  if (reason === "removed") return <Removed {...page} />;
  return <WithRecords join={join} ending={ending} page={page} />;
}

type Page = Pick<ComponentProps<typeof EndedView>, "title" | "reason" | "onRejoin" | "home">;

function Removed(page: Page) {
  useNewPage();
  return <EndedView {...page} files={null} />;
}

/** The list stands below, and also on a page of its own. */
function WithRecords({ join, ending: { role, access }, page }: Omit<Props, "onRejoin"> & { page: Page }) {
  const listing = useRecordings({ roomId: join.room_id, session: join.session_token, role, access });
  const [showsRecords, openRecords] = useRecordsPage();
  useNewPage(showsRecords);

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
      {...page}
      onOpenRecords={listing ? openRecords : undefined}
      files={listing && <Files listing={listing} titled />}
    />
  );
}

/** Each page begins at its top, without a notice that belonged to the one before. */
function useNewPage(which?: unknown) {
  const say = useSay();
  useEffect(() => {
    document.getElementById("root")?.scrollTo(0, 0);
    say("");
  }, [which, say]);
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
