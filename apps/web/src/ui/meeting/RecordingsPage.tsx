import { getMeeting } from "../../api";
import type { Meeting, RoomId } from "../../generated/protocol";
import { pages } from "../../logic/pages";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { Files } from "../records/Files";
import { useRecordings } from "../records/Recordings";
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
  const { room_id: roomId, title, role, recording_access: access } = meeting;
  const recorded = useRecordings({ roomId, role, access, onUnauthorized: login.onLogInAgain });
  // The host has taken the permission back while the page was open.
  if (!recorded) return <PageState kind="forbidden" />;
  const files = (
    <Files
      roomId={roomId}
      role={role}
      listing={recorded.listing}
      onOpen={(recording) => window.location.assign(pages.transcript(roomId, recording))}
      onChanged={recorded.refresh}
    />
  );
  return <RecordsView title={title} files={files} account={login.menu} />;
}
