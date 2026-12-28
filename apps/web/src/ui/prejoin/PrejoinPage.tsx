import { useEffect, useRef, useState } from "react";
import { onLoginElsewhere } from "../../account";
import type { InviteInfo, JoinResponse } from "../../generated/protocol";
import { apiMessage, deviceProblems } from "../../logic/messages";
import {
  canChooseSpeaker,
  isRefused,
  listDevices,
  mediaFailure,
  onDevicesChanged,
  onMicrophonePermission,
  openCameraPreview,
  openMicrophonePreview,
  type CallSession,
  type DeviceKind,
  type DeviceOption,
  type MediaFailure,
} from "../../media";
import type { Stay } from "../../stay";
import { useLevel } from "../hooks";
import { LoginDialog } from "../login/LoginDialog";
import type { DeviceField } from "../parts/Devices";
import { useSay } from "../parts/Toast";
import { ClosedView } from "./ClosedView";
import { CheckingView, UnusableView } from "./InviteViews";
import { hasRoomForSettings, PrejoinView } from "./PrejoinView";
import { useEntry } from "./useEntry";

type Props = {
  invite: string;
  /** What has brought somebody back here. */
  problem: string | null;
  /** Of somebody who has joined already and first has to read that the call is recorded. */
  joined: Stay | null;
  onJoined: (join: JoinResponse, session: CallSession, stay: Stay) => void;
};

/** From the link into the call, with asking for it where that is needed. */
export function PrejoinPage({ invite, problem, joined, onJoined }: Props) {
  const entry = useEntry(invite, problem, joined, onJoined);
  const [logsIn, setLogsIn] = useState(false);
  const { invitation, askNow } = entry;
  const latest = useRef(askNow);
  latest.current = askNow;
  useEffect(() => onLoginElsewhere(() => latest.current()), []);

  switch (invitation.kind) {
    case "checking":
      return <CheckingView />;
    case "failed": {
      const { failure } = invitation;
      const isUnknown = failure.kind === "api" && failure.code === "not_found";
      return <UnusableView problem={isUnknown ? null : apiMessage(failure)} onRetry={entry.askAgain} />;
    }
  }
  const { info } = invitation;
  return (
    <>
      {entry.isClosed ? (
        <ClosedView stranger={info.logged_in_as} onLogin={() => setLogsIn(true)} />
      ) : (
        <JoinForm info={info} entry={entry} onLogin={() => setLogsIn(true)} />
      )}
      {logsIn && (
        <LoginDialog
          // The page below says who is logged in, and that they have no place in this meeting.
          stranger={null}
          onLoggedIn={() => {
            setLogsIn(false);
            askNow();
          }}
          onClose={() => setLogsIn(false)}
        />
      )}
    </>
  );
}

type Failures = Parameters<typeof deviceProblems>[0];

type FormProps = { info: InviteInfo; entry: ReturnType<typeof useEntry>; onLogin: () => void };

function JoinForm({ info, entry, onLogin }: FormProps) {
  const say = useSay();
  const { choices, choose, joining, problem } = entry;
  const [options, setOptions] = useState<Record<DeviceKind, DeviceOption[]>>({
    audioinput: [],
    audiooutput: [],
    videoinput: [],
  });
  const [failures, setFailures] = useState<Failures>({});
  const [listVersion, setListVersion] = useState(0);
  // Not before it is known that no notice about a recording comes below them.
  const [hasRoom] = useState(() => hasRoomForSettings() && info.recording_active === false);
  /** Null until somebody opens or closes them. */
  const [settings, setSettings] = useState<boolean | null>(null);
  const microphoneAllowed = useRef(false);

  const { devices } = choices;
  const sayRefused = () => say("機器へのアクセスが許可されていません");
  const note = (part: Failures) => setFailures((old) => ({ ...old, ...part }));
  const list = async (kind: DeviceKind, ask: boolean) => {
    const found = await listDevices(kind, ask);
    setOptions((old) => ({ ...old, [kind]: found }));
  };

  /** Asks the person for the microphone until it is allowed, since only then the browser tells the names. */
  async function findMicrophones(): Promise<MediaFailure | null> {
    try {
      await list("audioinput", !microphoneAllowed.current);
      microphoneAllowed.current = true;
      note({ microphone: null });
      return null;
    } catch (e) {
      const failure = mediaFailure(e);
      note({ microphone: failure });
      if (failure === "denied" && (await isRefused("camera"))) note({ camera: failure });
      return failure;
    }
  }

  const camera = useOpened(
    choices.camera,
    () => openCameraPreview(devices.videoinput),
    (failure) => {
      note({ camera: failure });
      if (!failure) return;
      choose({ camera: false });
      if (failure === "denied") sayRefused();
    },
    devices.videoinput,
  );

  useEffect(() => {
    const listAgain = () => setListVersion((version) => version + 1);
    const stops = [onDevicesChanged(listAgain), onMicrophonePermission(listAgain)];
    return () => stops.forEach((stop) => stop());
  }, []);

  useEffect(() => {
    void (async () => {
      await findMicrophones();
      await list("audiooutput", false).catch(() => {});
      await list("videoinput", false).catch(() => {});
    })();
  }, [listVersion, camera]);

  const microphoneRefused = failures.microphone === "denied";
  const microphoneOn = choices.microphone && !microphoneRefused;
  const settingsOpen = settings ?? (hasRoom && !microphoneRefused);

  // Only while somebody looks at the meter, and not beside the one of the call: some browsers do not open a
  // microphone twice. The browser is not asked for it before it has answered about the names.
  const microphone = useOpened(
    settingsOpen && microphoneOn && !joining && options.audioinput.length > 0,
    () => openMicrophonePreview(devices.audioinput),
    (failure) => note({ microphone: failure }),
    [devices.audioinput, ...options.audioinput.map(({ id }) => id)].join(" "),
  );
  const level = useLevel(microphone?.track ?? null);

  async function pressMicrophone() {
    if (!microphoneRefused) return choose({ microphone: !choices.microphone });
    if ((await findMicrophones()) === "denied") sayRefused();
    else choose({ microphone: true });
  }

  /** What the browser takes if nobody chooses, as far as it can be known. */
  function byDefault(kind: DeviceKind): string | undefined {
    const known = options[kind];
    // Some browsers list their default itself, under this name.
    if (known.length === 1 || known[0]?.id === "default") return known[0]!.id;
    return kind === "videoinput" ? camera?.deviceId : undefined;
  }

  const field = (kind: DeviceKind): DeviceField => ({
    options: options[kind],
    value: devices[kind] ?? byDefault(kind),
    onChange: (id) => choose({ devices: { ...devices, [kind]: id } }),
  });

  return (
    <PrejoinView
      title={info.room_title}
      role={info.role}
      recording={entry.recording}
      told={entry.told}
      loggedInAs={info.logged_in_as}
      onLogin={onLogin}
      asking={entry.asking}
      onAsk={entry.ask}
      onGiveUp={entry.giveUp}
      displayName={entry.name}
      onDisplayName={entry.setName}
      microphoneOn={microphoneOn}
      onMicrophone={() => void pressMicrophone()}
      cameraOn={choices.camera}
      onCamera={() => choose({ camera: !choices.camera })}
      preview={camera?.video ?? null}
      devices={{
        microphone: field("audioinput"),
        camera: field("videoinput"),
        speaker: canChooseSpeaker() && field("audiooutput"),
        level,
      }}
      settingsOpen={settingsOpen}
      onSettings={setSettings}
      problems={[...deviceProblems(failures), ...(problem ? [problem] : [])]}
      joining={joining}
      onJoin={entry.join}
    />
  );
}

/** A device that is open while it is wanted. Another `which` opens it anew. */
function useOpened<T extends { stop: () => void }>(
  wanted: boolean,
  open: () => Promise<T>,
  onResult: (failure: MediaFailure | null) => void,
  which: string | undefined,
): T | null {
  const [opened, setOpened] = useState<T | null>(null);
  const latest = useRef({ open, onResult });
  latest.current = { open, onResult };

  useEffect(() => {
    if (!wanted) return;
    let cancelled = false;
    let stop: (() => void) | undefined;
    latest.current.open().then(
      (device) => {
        // Nobody would switch it off.
        if (cancelled) return device.stop();
        stop = device.stop;
        latest.current.onResult(null);
        setOpened(device);
      },
      (e) => {
        if (!cancelled) latest.current.onResult(mediaFailure(e));
      },
    );
    return () => {
      cancelled = true;
      stop?.();
      setOpened(null);
    };
  }, [wanted, which]);
  return opened;
}
