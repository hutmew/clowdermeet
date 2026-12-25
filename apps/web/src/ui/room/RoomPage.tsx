import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { JoinResponse } from "../../generated/protocol";
import { mediaMessage, type MediaDevice } from "../../logic/messages";
import { canSeeRecordings, parseRecordingMetadata, recordingAccess } from "../../logic/recording";
import type { CallSession, EndReason, MediaFailure } from "../../media";
import { forgetStay, remember, type Choices } from "../../stay";
import { useChange } from "../hooks";
import { useSay } from "../parts/Toast";
import { Recordings } from "../records/Recordings";
import { roomNotices } from "./roomNotices";
import { RoomView } from "./RoomView";
import { useAccess, useGuestLink } from "./useInviting";
import { useDevices } from "./useDevices";
import { useLook } from "./useLook";
import { useRecording } from "./useRecording";
import { useSpeaker } from "./useSpeaker";

type Props = {
  join: JoinResponse;
  session: CallSession;
  /** What went wrong with the camera that somebody came in with, if anything. */
  cameraAtJoin: Promise<MediaFailure | null>;
  /** On the server's clock. */
  joinedAt: number;
  onEnded: (reason: EndReason) => void;
};

/** Brings together what the call, the server and the person say, and gives it to the view. */
export function RoomPage({ join, session, cameraAtJoin, joinedAt, onEnded }: Props) {
  const say = useSay();
  const call = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const [problem, setProblem] = useState<string | null>(null);
  const [cameraProblem, setCameraProblem] = useState<MediaFailure | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [connectionClosed, setConnectionClosed] = useState(false);
  /** Somebody has pressed something to be heard, and does not know yet what comes of it. */
  const triedMicrophone = useRef(false);
  const { look, isNarrow, ...lookActions } = useLook();
  const state = parseRecordingMetadata(call.recordingMetadata);
  const access = recordingAccess(call.recordingMetadata, join.recording_access);
  const mayList = canSeeRecordings(join.role, access);
  const { startsAnew, ...recording } = useRecording(join, state, setProblem);
  const devices = useDevices(call, look, (kind, device, id) =>
    run(device, session.switchDevice(kind, id), { devices: { [kind]: id } }),
  );
  const accessSetting = useAccess(join, access, setProblem);
  const guestLink = useGuestLink(join, setProblem);
  const [own, ...others] = call.people;
  const speaker = useSpeaker(others);
  const sayRefused = () => say("機器へのアクセスが許可されていません");
  // Nobody can be muted who may not speak. The button then tries again, as before joining.
  const micOn = call.micOn && call.micProblem !== "denied";

  useEffect(() => {
    if (call.status.kind === "ended") onEnded(call.status.reason);
  }, [call.status, onEnded]);

  useEffect(() => {
    let gone = false;
    void cameraAtJoin.then((failure) => {
      if (!gone && failure) setCameraProblem(failure);
    });
    return () => {
      gone = true;
    };
  }, [cameraAtJoin]);

  // The next time is worth a new notice.
  useChange(call.status.kind, () => setConnectionClosed(false));
  useChange(call.micRefusals, () => {
    // Otherwise the notice is enough.
    if (triedMicrophone.current) sayRefused();
    triedMicrophone.current = false;
  });
  // Also when it was stopped in the browser's own bar.
  useChange(call.screenOn, (on) => {
    say(on ? "画面を共有しています" : "画面共有を停止しました");
    if (on && isNarrow()) lookActions.setPanel(null);
  });
  // Otherwise it would open by itself once the host allows it again.
  useChange(mayList, (may) => !may && look.panel === "records" && lookActions.setPanel(null));
  // Under the finger the menu would turn from starting into stopping.
  useChange(startsAnew, () => look.menu === "record" && lookActions.setMenu(null));

  /** `choice` is what a reload brings back, if the action works. Resolves to what went wrong. */
  async function run(device: MediaDevice, action: Promise<MediaFailure | null>, choice: Partial<Choices> = {}) {
    setProblem(null);
    const failure = await action;
    if (failure) setProblem(mediaMessage(device, failure));
    else remember(choice);
    return failure;
  }

  /** Nobody else tries again, so its problem is told until then, as with the microphone. */
  async function setCamera(on: boolean) {
    setProblem(null);
    const failure = await session.setCamera(on);
    setCameraProblem(failure);
    if (failure === "denied") sayRefused();
    if (!failure) remember({ camera: on });
  }

  function setMicrophone(on: boolean) {
    triedMicrophone.current = on;
    session.setMicrophone(on);
    remember({ microphone: on });
  }

  function leave() {
    if (leaving) return;
    setLeaving(true);
    // On purpose, so this tab is not this participant any more.
    forgetStay();
    void session.leave();
  }

  return (
    <RoomView
      title={join.room_title}
      // The media room says it too, but only a moment later.
      me={{ ...own!, role: join.role }}
      others={others}
      speaker={speaker}
      joinedAt={joinedAt}
      signal={call.signal}
      micOn={micOn}
      micSent={call.micSent}
      cameraOn={call.cameraOn}
      screenOn={call.screenOn}
      devices={devices}
      recording={state}
      recordingBusy={recording.busy}
      records={
        mayList && (
          <Recordings
            roomId={join.room_id}
            session={join.session_token}
            role={join.role}
            recordingStatus={state?.status}
          />
        )
      }
      access={accessSetting}
      guestLink={guestLink}
      notices={roomNotices({
        call,
        cameraProblem,
        connectionClosed,
        recording: state,
        mayList,
        problem,
        onCloseConnection: () => setConnectionClosed(true),
        onStartAudio: () => void session.startAudio(),
        onRetryMicrophone: () => setMicrophone(true),
        onOnlyListen: () => setMicrophone(false),
        onRetryCamera: () => void setCamera(true),
        onCloseCamera: () => setCameraProblem(null),
        onCloseProblem: () => setProblem(null),
        onOpenRecords: () => lookActions.setPanel("records"),
      })}
      leaving={leaving}
      // The list goes with the permission.
      look={look.panel === "records" && !mayList ? { ...look, panel: null } : look}
      actions={{
        ...lookActions,
        setMicrophone,
        setCamera: (on) => void setCamera(on),
        setShare: (on) => void run("screen", session.setScreenShare(on)),
        pickDevice: (kind, id) => void devices.choose(kind, id).then((failure) => failure || say("機器を変更しました")),
        setSettings: (open) => {
          // Something else is tried now, and the dialog tells what comes of that.
          if (open) setProblem(null);
          lookActions.setSettings(open);
        },
        startRecording: recording.start,
        stopRecording: recording.stop,
        leave,
      }}
    />
  );
}
