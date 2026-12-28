import { useState } from "react";
import { getMeeting } from "../../api";
import type { Meeting, RecordingId, RoomId } from "../../generated/protocol";
import { pages } from "../../logic/pages";
import type { Login } from "../login/LoginGate";
import { MissingView } from "../missing/MissingView";
import { PageState } from "../parts/PageState";
import { findRecording, useRecordings } from "../records/Recordings";
import { Transcript } from "../transcript/Transcript";
import { useLoaded } from "../useLoaded";
import { RecordingsPage } from "./RecordingsPage";

type Props = { login: Login; room: RoomId; recording: RecordingId };

/** What was said in one recording, for somebody who comes from the dashboard, and not out of the call. */
export function TranscriptPage({ login, room, recording }: Props) {
  // The way back does not load the page anew. What has just been done to the transcript can still be told on the list.
  const list = pages.recordings(room);
  const [isLeft, setLeft] = useState(() => window.location.pathname === list);
  if (isLeft) return <RecordingsPage login={login} room={room} />;
  return (
    <OfMeeting
      login={login}
      room={room}
      recording={recording}
      onBack={() => {
        window.history.pushState(null, "", list);
        setLeft(true);
      }}
    />
  );
}

type Back = { onBack: () => void };

function OfMeeting({ login, room, recording, onBack }: Props & Back) {
  const { state } = useLoaded(() => getMeeting(room), login.toFailure);
  if (state.kind !== "loaded") return <PageState {...state} />;
  const { control, recording_access } = state.value;
  if (!control && recording_access !== "everyone") return <PageState kind="forbidden" />;
  return <OfRecording login={login} meeting={state.value} id={recording} onBack={onBack} />;
}

function OfRecording({ login, meeting, id, onBack }: { login: Login; meeting: Meeting; id: RecordingId } & Back) {
  const { room_id: roomId, title, role, recording_access: access } = meeting;
  const recorded = useRecordings({ roomId, role, access, onUnauthorized: login.onLogInAgain });
  // The host has taken the permission back while the page was open.
  if (!recorded) return <PageState kind="forbidden" />;
  const { listing, services, refresh } = recorded;
  if (listing.kind === "loading") return <PageState kind="loading" />;
  if (listing.kind === "failed") {
    return <PageState kind="failed" text={listing.text} onReload={listing.onReload ?? login.onLogInAgain} />;
  }
  const recording = findRecording(listing, id);
  if (!recording) return <MissingView />;
  return (
    <Transcript
      roomId={roomId}
      role={role}
      recording={recording}
      services={services}
      place={{ kind: "page", title, account: login.menu }}
      onBack={onBack}
      onChanged={refresh}
    />
  );
}
