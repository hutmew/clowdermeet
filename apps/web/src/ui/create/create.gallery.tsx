import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { meetingText } from "../../logic/messages";
import { account, everybody, hundred, invited, longName } from "../meeting/sample";
import { CreateView, firstDraft } from "./CreateView";

const { people } = samples;

type Changes = Partial<Parameters<typeof CreateView>[0]["draft"]> &
  Partial<Pick<Parameters<typeof CreateView>[0], "people" | "creating" | "error">>;

const create = ({ people: others = everybody, creating = false, error = null, ...draft }: Changes = {}) => (
  <CreateView
    account={account()}
    draft={{ ...firstDraft(people.A), ...draft }}
    onChange={nothing}
    people={others}
    creating={creating}
    error={error}
    onCreate={nothing}
  />
);

const picked = [invited(people.B, true), invited(people.G), invited(longName)];

export const views: GalleryViews = {
  // As it opens: the title has the focus and is selected.
  create: { node: create(), after: () => document.querySelector<HTMLInputElement>(".fields input")?.select() },
  "create-empty": { node: create({ title: "" }) },
  "create-added": { node: create({ invited: picked, guestEntry: "open", access: "everyone" }) },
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
};
