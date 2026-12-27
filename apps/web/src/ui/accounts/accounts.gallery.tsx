import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import type { ManagedAccount } from "../../generated/protocol";
import { accountsText } from "../../logic/messages";
import { account, longName } from "../meeting/sample";
import { AccountsView, type AccountForm, type Loss } from "./AccountsView";

const { people } = samples;

const managed = (letter: keyof typeof people, more: Partial<ManagedAccount> = {}): ManagedAccount => ({
  id: letter,
  email: `${letter.toLowerCase()}@example.com`,
  display_name: people[letter],
  is_admin: false,
  disabled: false,
  has_password: true,
  ...more,
});
const all = [
  managed("A", { is_admin: true }),
  managed("B"),
  managed("C", { has_password: false }),
  managed("D", { disabled: true, has_password: false }),
  managed("E", { display_name: longName, email: "very.long.address.of.somebody@department.example.com" }),
];

const form = (more: Partial<AccountForm> = {}): AccountForm => ({
  email: "",
  onEmail: nothing,
  name: "",
  onName: nothing,
  busy: false,
  problem: null,
  onSend: nothing,
  ...more,
});

type Props = Parameters<typeof AccountsView>[0];

const asked = (about: Loss): Props["question"] => ({
  about,
  name: people.B,
  busy: false,
  problem: null,
  onConfirm: nothing,
  onCancel: nothing,
});

const accounts = (more: Partial<Props> = {}) => (
  <AccountsView
    account={account({ isAdmin: true })}
    ownId="A"
    create={form()}
    link={null}
    accounts={all}
    problem={null}
    menu={null}
    onMenu={nothing}
    onPasswordLink={nothing}
    onEdit={nothing}
    onStop={nothing}
    onResume={nothing}
    edit={null}
    question={null}
    {...more}
  />
);

export const views: GalleryViews = {
  accounts: { node: accounts(), addition: true },
  "accounts-narrow": { node: accounts(), addition: true },
  "accounts-menu": { node: accounts({ menu: "B" }), addition: true },
  "accounts-link": {
    node: accounts({
      link: { name: people.C, url: "https://meet.example/password#sample", onCopy: nothing },
    }),
    after: () => document.querySelector<HTMLInputElement>(".invite input")?.select(),
    addition: true,
  },
  "accounts-edit": {
    node: accounts({ edit: { ...form({ email: "b@example.com", name: people.B }), onCancel: nothing } }),
    addition: true,
  },
  "accounts-stop": { node: accounts({ question: asked("stop") }), addition: true },
  "accounts-new-link": { node: accounts({ question: asked("link") }), addition: true },
  "accounts-error": {
    node: accounts({ create: form({ email: "b@example.com", name: people.F, problem: accountsText.taken }) }),
    addition: true,
  },
};
