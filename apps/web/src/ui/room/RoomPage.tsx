import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { JoinResponse, RecordingId } from "../../generated/protocol";
import { mediaMessage, roleChanged, type MediaDevice } from "../../logic/messages";
import {
  canSeeRecordings,
  guestEntry,
  isActive,
  isHostOrCoHost,
  parseRecordingMetadata,
  recordingAccess,
} from "../../logic/recording";
import { textServices, toldSentence } from "../../logic/transcript";
import type { CallSession, MediaFailure } from "../../media";
import { forgetStay, remember, type Choices } from "../../stay";
import type { Ending } from "../ended/Ended";
import { useChange } from "../hooks";
import { LoginDialog } from "../login/LoginDialog";
import { useSay } from "../parts/Toast";
import { Recordings } from "../records/Recordings";
import { CallSettings } from "./CallSettings";
import { roomNotices } from "./roomNotices";
import { RoomView } from "./RoomView";
import { useCallLogin } from "./useCallLogin";
import { useAccess, useGuestLink } from "./useInviting";
import { useDevices } from "./useDevices";
import { useLook } from "./useLook";
import { useRecording } from "./useRecording";
import { useRemoval } from "./useRemoval";
import { useRequests } from "./useRequests";
import { useSpeaker } from "./useSpeaker";

type Props = {
  join: JoinResponse;
  session: CallSession;
  /** What went wrong with the camera that somebody came in with, if anything. */
  cameraAtJoin: Promise<MediaFailure | null>;
  /** On the server's clock. */
  joinedAt: number;
  onEnded: (ending: Ending) => void;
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
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** What they have closed about where the recording of now may go. */
  const [toldClosed, setToldClosed] = useState<string | null>(null);
  /** The recording whose transcript is open in the panel, in place of the list. */
  const [reading, setReading] = useState<RecordingId | null>(null);
  const [own, ...others] = call.people;
  // The media room says it, a moment after joining. From then on nothing else counts.
  const role = own?.role ?? join.role;
  const mayControl = isHostOrCoHost(role);
  const state = parseRecordingMetadata(call.roomMetadata);
  const access = recordingAccess(call.roomMetadata, join.recording_access);
  const entry = guestEntry(call.roomMetadata, join.guest_entry);
  const mayList = canSeeRecordings(role, access);
  const sentence = toldSentence(textServices(call.roomMetadata));
  const { startsAnew, ...recording } = useRecording(join, state, setProblem);
  const devices = useDevices(call, look, (kind, device, id) =>
    run(device, session.switchDevice(kind, id), { devices: { [kind]: id } }),
  );
  const accessSetting = useAccess(join, role, access, setProblem);
  const guestLink = useGuestLink(join, setProblem);
  const { requests, announced, closeAnnouncement } = useRequests(join.room_id, mayControl && entry === "ask");
  const removal = useRemoval(join.room_id, others, entry);
  const login = useCallLogin(join, setProblem);
  const speaker = useSpeaker(others);
  const sayRefused = () => say("機器へのアクセスが許可されていません");
  // Nobody can be muted who may not speak. The button then tries again, as before joining.
  const micOn = call.micOn && call.micProblem !== "denied";

  useEffect(() => {
    if (call.status.kind === "ended") {
      onEnded({ reason: call.status.reason, role, access, loggedInAs: login.loggedInAs });
    }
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
  const isOver = state !== null && !isActive(state);
  useEffect(() => {
    // They are told again of the next one. A media room that says nothing for a moment is not the end of this one.
    if (isOver) setToldClosed(null);
  }, [isOver]);
  // Whoever opens the list wants the list, also from the text of one of its recordings.
  const setPanel: typeof lookActions.setPanel = (panel) => {
    setReading(null);
    lookActions.setPanel(panel);
  };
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
  useChange(role, (now) => {
    say(roleChanged(now));
    if (now !== "guest") login.close();
  });
  // What is open goes with the right to it, and does not come back by itself.
  useChange(mayControl, (may) => {
    if (may) return;
    setSettingsOpen(false);
    removal.close();
    if (look.menu === "record") lookActions.setMenu(null);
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
    // Or the person has changed their mind while it opened.
    if (!failure && session.getSnapshot().cameraOn === on) remember({ camera: on });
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

  const room = (
    <RoomView
      title={join.room_title}
      me={{ ...own!, role }}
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
            role={role}
            access={access}
            recordingStatus={state?.status}
            open={reading}
            onOpen={setReading}
          />
        )
      }
      reading={reading !== null}
      access={mayControl ? accessSetting : undefined}
      guestLink={mayControl ? guestLink : undefined}
      requests={mayControl ? requests : undefined}
      settings={
        mayControl
          ? {
              onOpen: () => {
                // The link may be another one afterwards.
                guestLink.forget();
                setSettingsOpen(true);
              },
              // It stands beside the view, because it loads the settings by itself.
              dialog: null,
            }
          : undefined
      }
      remove={mayControl ? removal : undefined}
      onLogin={role === "guest" ? login.open : undefined}
      notices={roomNotices({
        call,
        cameraProblem,
        connectionClosed,
        recording: state,
        mayList,
        requests: { count: announced, onOpen: () => lookActions.setPanel("people"), onClose: closeAnnouncement },
        problem,
        told: { text: sentence, closed: toldClosed, onClose: () => setToldClosed(sentence) },
        onCloseConnection: () => setConnectionClosed(true),
        onStartAudio: () => void session.startAudio(),
        onRetryMicrophone: () => setMicrophone(true),
        onOnlyListen: () => setMicrophone(false),
        onRetryCamera: () => void setCamera(true),
        onCloseCamera: () => setCameraProblem(null),
        onCloseProblem: () => setProblem(null),
        onOpenRecords: () => setPanel("records"),
      })}
      leaving={leaving}
      // The list goes with the permission.
      look={look.panel === "records" && !mayList ? { ...look, panel: null } : look}
      actions={{
        ...lookActions,
        setPanel,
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
  return (
    <>
      {room}
      {settingsOpen && mayControl && (
        <CallSettings
          roomId={join.room_id}
          guestEntry={entry}
          access={access}
          onClose={() => setSettingsOpen(false)}
        />
      )}
      {login.dialog && role === "guest" && (
        <LoginDialog duringCall {...login.dialog} onLoggedIn={login.onLoggedIn} onClose={login.close} />
      )}
    </>
  );
}
