import { nothing, type GalleryViews } from "../../gallery/gallery";
import { picture, samples } from "../../gallery/samples";
import { apiMessage, connectMessage, deviceProblems } from "../../logic/messages";
import { toldSentence } from "../../logic/transcript";
import { sampleServices } from "../records/sample";
import { ClosedView } from "./ClosedView";
import { CheckingView, UnusableView } from "./InviteViews";
import type { Asking } from "./PrejoinView";
import { ReturningView } from "./ReturningView";
import { guest, prejoin } from "./sample";

const { people } = samples;

const recorded = { recording: true, settingsOpen: false };

const asked = (asking: Asking, more: Parameters<typeof guest>[0] = {}) => ({
  node: guest({ asking, ...more }),
  addition: true as const,
});
const waiting = { kind: "waiting", late: false, offline: false } as const;

export const views: GalleryViews = {
  prejoin: { node: prejoin() },
  "prejoin-guest": { node: prejoin({ role: "guest", loggedInAs: null, displayName: people.E, ...recorded }) },
  "prejoin-co": { node: prejoin({ role: "co_host", loggedInAs: people.F, displayName: people.F, ...recorded }) },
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
  "prejoin-logged-in": { node: prejoin({ ai: undefined }), addition: true },
  "prejoin-invited": {
    node: prejoin({ ai: undefined, role: "invited", loggedInAs: people.G, displayName: people.G }),
    addition: true,
  },
  "prejoin-guest-open": { node: guest({ asking: null, recording: false }), addition: true },
  "prejoin-logged-in-guest": asked({ kind: "ready" }, { loggedInAs: people.C, displayName: people.C }),
  "prejoin-ask": asked({ kind: "ready" }),
  "prejoin-ask-narrow": asked({ kind: "ready" }),
  "prejoin-waiting": asked(waiting),
  "prejoin-waiting-narrow": asked(waiting),
  "prejoin-waiting-h600": asked(waiting),
  "prejoin-waiting-late": asked({ ...waiting, late: true }),
  "prejoin-waiting-offline": asked({ ...waiting, late: true, offline: true }),
  "prejoin-recording-told": {
    node: prejoin({
      ai: undefined,
      role: "guest",
      loggedInAs: null,
      displayName: people.E,
      ...recorded,
      told: toldSentence(sampleServices),
    }),
    addition: true,
  },
  "prejoin-let-in-recorded": asked({ kind: "let_in" }, { recording: true }),
  "prejoin-refused": asked({ kind: "refused", mayAskAgain: false }),
  "prejoin-refused-again": asked({ kind: "refused", mayAskAgain: true }),
  "prejoin-ended": asked({ kind: "ended" }),
  "prejoin-full": asked({ kind: "full" }),
  "prejoin-closed": { node: <ClosedView stranger={null} onLogin={nothing} />, addition: true },
  "prejoin-closed-narrow": { node: <ClosedView stranger={null} onLogin={nothing} />, addition: true },
  "prejoin-closed-stranger": { node: <ClosedView stranger={people.C} onLogin={nothing} />, addition: true },
  returning: { node: <ReturningView problem={null} onGiveUp={nothing} />, addition: true },
  "returning-problem": {
    node: <ReturningView problem={apiMessage({ kind: "unreachable" })} onGiveUp={nothing} />,
    addition: true,
  },
};
