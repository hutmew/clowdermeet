import { getMeeting } from "../../api";
import type { Meeting, RoomId } from "../../generated/protocol";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { Files, useRecordings } from "../records/Recordings";
import { RecordsView } from "../records/RecordsView";
import { useLoaded } from "../useLoaded";

type Props = { login: Login; room: RoomId };

/** The recordings of a meeting for somebody who comes from the dashboard, and not out of the call. */
export function RecordingsPage({ login, room }: Props) {
  const { state } = useLoaded(() => getMeeting(room), login.toFailure);
  if (state.kind !== "loaded") return <PageState {...state} />;
  const { control, recording_access } = state.value;
  if (!control && recording_access !== "everyone") return <PageState kind="forbidden" />;
  return <Records login={login} meeting={state.value} />;
}

function Records({ login, meeting }: { login: Login; meeting: Meeting }) {
  const { room_id, title, role, recording_access: access } = meeting;
  const listing = useRecordings({ roomId: room_id, role, access, onUnauthorized: login.onLogInAgain });
  // The host has taken the permission back while the page was open.
  if (!listing) return <PageState kind="forbidden" />;
  return <RecordsView title={title} files={<Files listing={listing} />} account={login.menu} />;
}
