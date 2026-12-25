import { nothing, type GalleryViews } from "../../gallery/gallery";
import { picture, samples } from "../../gallery/samples";
import { apiMessage, connectMessage, deviceProblems } from "../../logic/messages";
import { CheckingView, UnusableView } from "./InviteViews";
import { hasRoomForSettings, PrejoinView } from "./PrejoinView";
import { ReturningView } from "./ReturningView";

const { devices, people, title } = samples;

const field = (names: string[]) => ({
  options: names.map((name) => ({ id: name, label: name })),
  value: names[0],
  onChange: nothing,
});

const prejoin = ({ microphoneOn = true, ...more }: Partial<Parameters<typeof PrejoinView>[0]> = {}) => (
  <PrejoinView
    title={title}
    role="host"
    recording={false}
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

const recorded = { recording: true, settingsOpen: false };

export const views: GalleryViews = {
  prejoin: { node: prejoin() },
  "prejoin-guest": { node: prejoin({ role: "guest", displayName: people.E, ...recorded }) },
  "prejoin-co": { node: prejoin({ role: "co_host", displayName: people.F, ...recorded }) },
  "prejoin-camera": { node: prejoin({ cameraOn: true, preview: picture(3) }) },
  "prejoin-devices": {
    node: prejoin(),
    after: () => {
      // As somebody gets there with the mouse. It closes them where they were open by themselves.
      const summary = document.querySelector("summary");
      if (!summary) return;
      summary.scrollIntoView({ block: summary.getBoundingClientRect().top > innerHeight ? "center" : "nearest" });
      summary.focus({ preventScroll: true, focusVisible: false } as FocusOptions);
      summary.click();
    },
  },
  "prejoin-denied": {
    node: prejoin({
      microphoneOn: false,
      settingsOpen: false,
      problems: deviceProblems({ microphone: "denied", camera: "denied" }),
    }),
  },
  "prejoin-error": { node: prejoin({ problems: [connectMessage("other")] }) },
  "prejoin-loading": { node: <CheckingView /> },
  "prejoin-invalid": { node: <UnusableView problem={null} onRetry={nothing} /> },
  // As it is in real use today.
  "prejoin-today": { node: prejoin({ ai: undefined }), addition: true },
  "prejoin-busy": { node: prejoin({ ai: undefined, joining: true }), addition: true },
  "prejoin-no-microphone": {
    node: prejoin({
      ai: undefined,
      problems: deviceProblems({ microphone: "not_found", camera: "in_use" }),
    }),
    addition: true,
  },
  "prejoin-unreachable": {
    node: <UnusableView problem={apiMessage({ kind: "unreachable" })} onRetry={nothing} />,
    addition: true,
  },
  returning: { node: <ReturningView problem={null} onGiveUp={nothing} />, addition: true },
  "returning-problem": {
    node: <ReturningView problem={apiMessage({ kind: "unreachable" })} onGiveUp={nothing} />,
    addition: true,
  },
};
