import { useEffect, useRef, useState } from "react";
import { getInvite, toApiFailure, type ApiFailure } from "../../api";
import type { InviteInfo } from "../../generated/protocol";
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
  type DeviceKind,
  type DeviceOption,
  type MediaFailure,
} from "../../media";
import type { Choices } from "../../stay";
import { useLevel, usePolling } from "../hooks";
import type { DeviceField } from "../parts/Devices";
import { useSay } from "../parts/Toast";
import { CheckingView, UnusableView } from "./InviteViews";
import { hasRoomForSettings, PrejoinView } from "./PrejoinView";

type Invite =
  | { kind: "checking" }
  | { kind: "ready"; info: InviteInfo }
  | { kind: "failed"; failure: ApiFailure };

type Props = {
  invite: string;
  joining: boolean;
  error: string | null;
  /** The choices can be asked for again: somebody may still mute themselves while it is connecting. */
  onJoin: (displayName: string, choices: () => Choices) => void;
};

/** From the link to the form. */
export function PrejoinPage({ invite, ...form }: Props) {
  const [state, setState] = useState<Invite>({ kind: "checking" });
  const [attempt, setAttempt] = useState(0);

  // Asked again and again so that the recording warning is still true when the person joins.
  usePolling(
    async () => {
      try {
        const info = await getInvite(invite);
        setState({ kind: "ready", info });
      } catch (e) {
        const failure = toApiFailure(e);
        // A passing outage must not take away a form the person is filling in.
        setState((old) =>
          old.kind === "ready" && failure.kind === "unreachable" ? old : { kind: "failed", failure },
        );
      }
    },
    4000,
    attempt,
  );

  switch (state.kind) {
    case "checking":
      return <CheckingView />;
    case "ready":
      return <JoinForm info={state.info} {...form} />;
    case "failed": {
      const { failure } = state;
      const isUnknown = failure.kind === "api" && failure.code === "not_found";
      return (
        <UnusableView
          problem={isUnknown ? null : apiMessage(failure)}
          onRetry={() => {
            setState({ kind: "checking" });
            setAttempt(attempt + 1);
          }}
        />
      );
    }
  }
}

type Failures = Parameters<typeof deviceProblems>[0];

function JoinForm({ info, joining, error, onJoin }: Omit<Props, "invite"> & { info: InviteInfo }) {
  const say = useSay();
  const [displayName, setDisplayName] = useState("");
  const [choices, setChoices] = useState<Choices>({ microphone: true, camera: false, devices: {} });
  const [options, setOptions] = useState<Record<DeviceKind, DeviceOption[]>>({
    audioinput: [],
    audiooutput: [],
    videoinput: [],
  });
  const [failures, setFailures] = useState<Failures>({});
  const [listVersion, setListVersion] = useState(0);
  const [hasRoom] = useState(() => hasRoomForSettings() && !info.recording_active);
  /** Null until somebody opens or closes them. */
  const [settings, setSettings] = useState<boolean | null>(null);
  const microphoneAllowed = useRef(false);
  const latest = useRef(choices);
  latest.current = choices;

  const { devices } = choices;
  const sayRefused = () => say("機器へのアクセスが許可されていません");
  const choose = (part: Partial<Choices>) => setChoices((old) => ({ ...old, ...part }));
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
      recording={info.recording_active}
      displayName={displayName}
      onDisplayName={setDisplayName}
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
      problems={[...deviceProblems(failures), ...(error ? [error] : [])]}
      joining={joining}
      onJoin={() => onJoin(displayName.trim(), () => latest.current)}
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
