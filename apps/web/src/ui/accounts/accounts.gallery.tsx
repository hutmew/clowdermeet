import type { ComponentProps } from "react";
import { nothing, type GalleryViews } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type { ManagedAccount, RegistrationLinkEntry } from "../../generated/protocol";
import { accountsText, apiMessage, passwordText, registeringText } from "../../logic/messages";
import { account, longName, person } from "../meeting/sample";
import { AccountsView, type AccountsQuestion, type Step } from "./AccountsView";

const { people } = samples;

const managed = (letter: keyof typeof people, more: Partial<ManagedAccount> = {}): ManagedAccount => ({
  id: letter,
  email: `${letter.toLowerCase()}@example.com`,
  display_name: people[letter],
  email_proven: true,
  is_admin: false,
  disabled: false,
  has_password: true,
  ...more,
});
const [a, b] = [managed("A", { is_admin: true }), managed("B")];
const long = managed("E", { display_name: longName, email: "very.long.address.of.somebody@department.example.com" });
const all = [a, b, managed("C", { has_password: false }), managed("D", { disabled: true, has_password: false }), long];
/** With another administrator, and every tag that there is. */
const many = [
  a,
  managed("B", { is_admin: true }),
  managed("C", { email_proven: false }),
  managed("D", { is_admin: true, disabled: true, has_password: false, email_proven: false }),
  long,
  managed("F"),
  managed("G"),
  ...Array.from({ length: 8 }, (_, i) =>
    managed("F", { id: `${i}`, display_name: `参加者${i + 1}`, email: `${i + 1}@example.com` }),
  ),
];

const day = 86_400_000;
const link = (ending: string, max_uses: number, uses: number, days: number): RegistrationLinkEntry => ({
  id: ending,
  ending,
  max_uses,
  uses,
  made_by: person(days > 2 ? people.B : people.A),
  created_at: now - days * day,
  expires_at: now + (7 - days) * day,
});
const some = [link("3f9a", 10, 3, 1), link("08c2", 1, 0, 2), link("b71e", 100, 42, 5)];

type Props = ComponentProps<typeof AccountsView>;

type Changes = Partial<Omit<Props, "registering" | "links">> & {
  registering?: Partial<Props["registering"]>;
  links?: Partial<Props["links"]>;
};

const accounts = ({ registering, links, ...more }: Changes = {}) => (
  <AccountsView
    account={account({ isAdmin: true })}
    ownId="A"
    registering={{
      who: "link",
      onWho: nothing,
      mail: true,
      domains: "",
      onDomains: nothing,
      saving: false,
      problem: null,
      onSave: nothing,
      ...registering,
    }}
    links={{
      links: [],
      closed: false,
      full: false,
      uses: 1,
      onUses: nothing,
      making: false,
      onMake: nothing,
      made: null,
      problem: null,
      onEnd: nothing,
      ...links,
    }}
    accounts={all}
    problem={null}
    menu={null}
    onMenu={nothing}
    onStep={nothing}
    onResume={nothing}
    question={null}
    {...more}
  />
);

const state = { busy: false, problem: null, onConfirm: nothing, onCancel: nothing };
const asked = (step: Step, about: ManagedAccount, value = "", problem: string | null = null): AccountsQuestion => ({
  ...state,
  step,
  about,
  password: { email: a!.email, value, onChange: nothing },
  problem,
});

/** The mail setting was taken out after this was chosen. Then nobody's address is proven. */
const noMail = all.map((one) => ({ ...one, email_proven: false }));

export const views: GalleryViews = {
  accounts: { node: accounts(), addition: true },
  "accounts-narrow": { node: accounts(), addition: true },
  "accounts-domains": {
    node: accounts({ registering: { who: "domains", domains: "example.com sales.example.com" } }),
    addition: true,
  },
  "accounts-domains-empty": {
    node: accounts({ registering: { who: "domains", problem: { text: registeringText.noDomain, atField: true } } }),
    addition: true,
  },
  "accounts-nobody": {
    node: accounts({ registering: { who: "nobody" }, links: { closed: true, links: some.slice(0, 1) } }),
    addition: true,
  },
  "accounts-anybody-question": { node: accounts({ question: { ...state, step: "anybody" } }), addition: true },
  "accounts-no-mail": { node: accounts({ registering: { mail: false }, accounts: noMail }), addition: true },
  "accounts-no-mail-domains": {
    node: accounts({ registering: { mail: false, who: "domains", domains: "example.com" }, accounts: noMail }),
    addition: true,
  },
  "accounts-links": { node: accounts({ links: { links: some, uses: 10 } }), addition: true },
  "accounts-new-link": {
    node: accounts({
      links: {
        links: [link("5d04", 10, 0, 0), ...some],
        uses: 10,
        made: { url: `https://meet.example/register#${"0c7be14f".repeat(7)}21a95d04`, maxUses: 10, onCopy: nothing },
      },
    }),
    after: () => document.querySelector<HTMLInputElement>(".invite input")?.select(),
    addition: true,
  },
  "accounts-menu": { node: accounts({ menu: "B" }), addition: true },
  "accounts-many": { node: accounts({ accounts: many }), addition: true },
  "accounts-make-admin": { node: accounts({ question: asked("make-admin", b!) }), addition: true },
  "accounts-make-admin-wrong": {
    node: accounts({ question: asked("make-admin", b!, "x".repeat(16), passwordText.wrongCurrent) }),
    addition: true,
  },
  "accounts-remove-admin": {
    node: accounts({ accounts: many, question: asked("remove-admin", many[1]!) }),
    addition: true,
  },
  "accounts-stop": { node: accounts({ question: asked("stop", b!) }), addition: true },
  "accounts-stop-admin": { node: accounts({ accounts: many, question: asked("stop", many[1]!) }), addition: true },
  "accounts-resumed": {
    node: accounts({ accounts: all.map((one) => ({ ...one, disabled: false })) }),
    toast: accountsText.resumed,
    addition: true,
  },
  "accounts-error": { node: accounts({ problem: apiMessage({ kind: "unreachable" }) }), addition: true },
};
