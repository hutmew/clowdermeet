import { nothing } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { hasRoomForSettings, PrejoinView } from "./PrejoinView";

const { devices, people, title } = samples;

const field = (names: string[]) => ({
  options: names.map((name) => ({ id: name, label: name })),
  value: names[0],
  onChange: nothing,
});

/** For the gallery only: the page before a call as the design shows it, for the host, with these differences. */
export const prejoin = ({ microphoneOn = true, ...more }: Partial<Parameters<typeof PrejoinView>[0]> = {}) => (
  <PrejoinView
    title={title}
    role="host"
    recording={false}
    loggedInAs={people.A}
    onLogin={nothing}
    asking={null}
    onAsk={nothing}
    onGiveUp={nothing}
    ai="ナギ"
    displayName={people.A}
    onDisplayName={nothing}
    microphoneOn={microphoneOn}
    onMicrophone={nothing}
    cameraOn={false}
    onCamera={nothing}
    preview={null}
    devices={{
      microphone: field(devices.microphones),
      camera: field(devices.cameras),
      speaker: field(devices.speakers),
      level: microphoneOn ? 19 / 32 : 0,
    }}
    settingsOpen={hasRoomForSettings()}
    onSettings={nothing}
    problems={[]}
    joining={false}
    onJoin={nothing}
    {...more}
  />
);

/** Somebody without an account, at a meeting where guests have to ask. */
export const guest = (more: Partial<Parameters<typeof PrejoinView>[0]> = {}) =>
  prejoin({
    role: "guest",
    recording: null,
    loggedInAs: null,
    asking: { kind: "ready" },
    ai: undefined,
    displayName: people.E,
    ...more,
  });
