import type { ServiceKind } from "../../api";
import { nothing, type GalleryViews } from "../../gallery/gallery";
import type { ServiceSettings } from "../../generated/protocol";
import { apiMessage, passwordText, servicesText } from "../../logic/messages";
import { draftOf, isHalfSet, settingOf, triedText, type ServiceDraft, type ServiceProblem, type Tried } from "../../logic/services";
import { account } from "../meeting/sample";
import {
  azure,
  bothSaved,
  forEverybody,
  nothingSet,
  speech,
  speechFixed,
  speechInEnv,
  summary,
} from "./sample";
import { ServerView } from "./ServerView";
import { ServiceDialog } from "./Services";
import { ServicesCard, type ServicePartProps } from "./ServicesCard";

type Changes = Partial<Record<ServiceKind, Partial<Pick<ServicePartProps, "testing" | "said">>>>;

/** The card, as it also stands in the own settings. */
export const services = (settings: ServiceSettings, shared: boolean, changes: Changes = {}) => {
  const part = (kind: ServiceKind): ServicePartProps => ({
    ...settingOf(settings, kind),
    testing: false,
    said: null,
    onChange: nothing,
    onRemove: nothing,
    onTest: nothing,
    ...changes[kind],
  });
  const both = { speech: part("speech"), summary: part("summary") };
  return <ServicesCard shared={shared} isHalf={isHalfSet(settings)} {...both} />;
};

type DialogChanges = { draft?: Partial<ServiceDraft>; password?: string; problem?: ServiceProblem };

/** The dialog over it, for another setting. */
export const changing = (
  kind: ServiceKind,
  settings: ServiceSettings,
  shared: boolean,
  { draft, password = "", problem }: DialogChanges = {},
) => (
  <ServiceDialog
    kind={kind}
    draft={{ ...draftOf(settings, kind), ...draft }}
    password={password}
    busy={false}
    problem={problem ?? null}
    shared={shared}
    settings={settings}
    ownEmail="a@example.com"
    onChange={nothing}
    onConfirm={nothing}
    onClose={nothing}
  />
);

export const removing = (kind: ServiceKind, settings: ServiceSettings, shared: boolean) => (
  <ServiceDialog
    kind={kind}
    draft={null}
    password=""
    busy={false}
    problem={null}
    shared={shared}
    settings={settings}
    ownEmail="a@example.com"
    onChange={nothing}
    onConfirm={nothing}
    onClose={nothing}
  />
);

const page = (settings: ServiceSettings, changes: Changes = {}, dialog: React.ReactNode = null) => (
  <ServerView
    account={account({ isAdmin: true })}
    services={
      <>
        {services(settings, true, changes)}
        {dialog}
      </>
    }
  />
);

const works = (kind: ServiceKind, service: string): { said: Tried } => ({ said: triedText("works", kind, service) });
const lost: ServiceSettings = {
  speech: { fixed: null, saved: { ...azure, ending: null, hours_per_day: 20 } },
  summary: { fixed: null, saved: summary({ service: "google", model: "gpt-6.2-sol", usual_model: false, model_of: "openai", tokens_per_day: 1_000_000 }) },
  ready: false,
};
const refused = triedText("unanswered", "speech", "Microsoft Azure");

export const views: GalleryViews = {
  server: { node: page(nothingSet), addition: true },
  "server-saved": {
    node: page(forEverybody, { summary: works("summary", "Anthropic") }),
    toast: servicesText.saved,
    addition: true,
  },
  "server-env": { node: page(speechInEnv), addition: true },
  "server-lost": { node: page(lost), addition: true },
  "server-refused": { node: page(forEverybody, { speech: { said: refused }, summary: { testing: true } }), addition: true },
  "server-speech": { node: page(forEverybody, {}, changing("speech", forEverybody, true)), addition: true },
  "server-speech-errors": {
    node: page(
      nothingSet,
      {},
      changing("speech", nothingSet, true, {
        draft: { service: "azure", resource: "https://name.example.com", key: "x".repeat(32), perDay: "0" },
        password: "x".repeat(16),
        problem: { at: "resource", text: servicesText.wrongResource },
      }),
    ),
    addition: true,
  },
  "server-summary": { node: page(nothingSet, {}, changing("summary", nothingSet, true)), addition: true },
  "server-remove": { node: page(forEverybody, {}, removing("summary", forEverybody, true)), addition: true },
  "server-narrow": { node: page(speechInEnv), addition: true },
  "server-speech-narrow": { node: page(forEverybody, {}, changing("speech", forEverybody, true)), addition: true },
};

/** For the settings, which show the same card. */
export const own = {
  nothing: services(nothingSet, false),
  saved: services(bothSaved, false, { speech: works("speech", "ElevenLabs") }),
  fixed: services(speechFixed, false),
  key: (
    <>
      {services(bothSaved, false)}
      {changing("summary", bothSaved, false, {
        draft: { service: "openai", key: "x".repeat(40) },
        password: "x".repeat(16),
        problem: { at: "key", text: apiMessage({ kind: "api", code: "key_of_another" }) },
      })}
    </>
  ),
  password: (
    <>
      {services({ ...bothSaved, speech: { fixed: null, saved: speech() } }, false)}
      {changing("speech", bothSaved, false, {
        password: "x".repeat(16),
        problem: { at: "password", text: passwordText.wrongCurrent },
      })}
    </>
  ),
  remove: (
    <>
      {services(speechFixed, false)}
      {removing("speech", speechFixed, false)}
    </>
  ),
};
