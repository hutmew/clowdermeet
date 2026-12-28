import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { addressText, invitedText, meetingText, tooOftenNoMail } from "../../logic/messages";
import { account, hundred, invited, inviting, longName, unknown } from "../meeting/sample";
import type { InvitedChanges } from "../parts/InvitedPeople";
import { CreateView, firstDraft } from "./CreateView";

const { people } = samples;

type Changes = Partial<Parameters<typeof CreateView>[0]["draft"]> &
  Partial<Pick<Parameters<typeof CreateView>[0], "texts" | "creating" | "error">> &
  Partial<Pick<InvitedChanges, "people" | "typed" | "mail">> & {
    /** What stands at the field for an address. */
    wrong?: string;
  };

const create = ({
  people: others = inviting.people,
  typed = "",
  mail = true,
  wrong,
  texts = false,
  creating = false,
  error = null,
  ...draft
}: Changes = {}) => (
  <CreateView
    account={account()}
    draft={{ ...firstDraft(people.A), ...draft }}
    onChange={nothing}
    inviting={{ ...inviting, people: others, typed, mail, problem: wrong ? { text: wrong } : null }}
    texts={texts}
    creating={creating}
    error={error}
    onCreate={nothing}
  />
);

/** Somebody who is known, and two whom nobody has met here yet. */
const typedIn = [invited(people.B, true), unknown("c@example.com"), unknown("very.long.address.of.somebody@example.com")];

const picked = [invited(people.B, true), invited(people.G), invited(longName)];

export const views: GalleryViews = {
  // As it opens: the title has the focus and is selected.
  create: { node: create(), after: () => document.querySelector<HTMLInputElement>(".fields input")?.select() },
  "create-empty": { node: create({ title: "" }) },
  "create-added": { node: create({ invited: picked, guestEntry: "open", access: "everyone", texts: true }) },
  "create-full": { node: create({ invited: hundred }) },
  "create-full-scrolled": {
    node: create({ invited: hundred }),
    after: () => document.getElementById("root")?.scrollTo(0, 10_000),
  },
  "create-error": { node: create({ invited: picked.slice(0, 1), error: meetingText.createFailed }) },
  "create-busy": { node: create({ invited: picked.slice(0, 1), creating: true }), addition: true },
  "create-closed": { node: create({ invited: picked.slice(0, 2), guestEntry: "closed" }), addition: true },
  "create-alone": { node: create({ people: { kind: "list", people: [] } }), addition: true },
  "create-people-loading": { node: create({ people: { kind: "loading" } }), addition: true },
  "create-people-failed": { node: create({ people: { kind: "failed", onRetry: nothing } }), addition: true },
  "create-people": { node: create({ invited: typedIn, typed: "d@example.com" }), addition: true },
  "create-people-own": { node: create({ typed: "a@example.com", wrong: invitedText.own }), addition: true },
  "create-people-again": {
    node: create({ invited: typedIn, typed: "C@example.com", wrong: invitedText.already }),
    addition: true,
  },
  "create-people-no-address": { node: create({ typed: "d@", wrong: addressText.wrong }), addition: true },
  "create-people-unknown": {
    node: create({ typed: "d@example.com", mail: false, wrong: invitedText.unknown("d@example.com") }),
    addition: true,
  },
  "create-people-limit": {
    node: create({ typed: "d@example.com", mail: false, wrong: tooOftenNoMail.hour }),
    addition: true,
  },
};
