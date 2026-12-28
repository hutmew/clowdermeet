import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { apiMessage, addressMessage, addressText, codeText, passwordText, registerText } from "../../logic/messages";
import type { CodeState } from "../parts/CodeForm";
import { CodeView, type Visitor } from "./ProofView";
import { RegisterClosedView, RegisterLinkUnusableView, RegisterNameView, RegisterView } from "./RegisterView";

const { people } = samples;
const stranger: Visitor = { next: "/", loggedInAs: null };
const email = "b@example.com";

const address = (more: Partial<Parameters<typeof RegisterView>[0]> = {}) => (
  <RegisterView
    {...stranger}
    email=""
    onEmail={nothing}
    link={null}
    mail
    busy={false}
    problem={null}
    onSend={nothing}
    {...more}
  />
);

const link = (value = "", optional = false) => ({ value, onChange: nothing, optional });
/** Not one that anybody was given. */
const pasted = `https://meet.example/register#${"0123456789abcdef".repeat(4)}`;

const code = (more: Partial<CodeState> = {}) => (
  <CodeView
    {...stranger}
    icon="users"
    text={codeText.sent(email)}
    onOtherAddress={nothing}
    code={{
      code: "",
      onCode: nothing,
      busy: false,
      problem: null,
      sentAgain: false,
      mayAgain: true,
      onAgain: nothing,
      onSend: nothing,
      ...more,
    }}
  />
);

/** Not a password of anybody: only the dots are seen. */
const typed = { name: people.B, password: "x".repeat(18) };
const last = (more: Partial<Parameters<typeof RegisterNameView>[0]> = {}) => (
  <RegisterNameView
    {...stranger}
    email={email}
    name=""
    onName={nothing}
    password=""
    onPassword={nothing}
    busy={false}
    problem={null}
    onFinish={nothing}
    {...more}
  />
);

const contact = "admin@example.com";
/** For as long as it takes to be told the longest of the three sentences. */
const limit = { kind: "api", code: "too_often", waitSeconds: 40 * 60 } as const;

export const views: GalleryViews = {
  register: { node: address(), addition: true },
  "register-link": { node: address({ link: link() }), addition: true },
  "register-link-bad": {
    node: address({ link: link(pasted), email, problem: { text: registerText.pastedUnusable, at: "link" } }),
    addition: true,
  },
  "register-link-needed": {
    node: address({ link: link(), email, problem: { text: registerText.linkNeeded, at: "link" } }),
    addition: true,
  },
  "register-link-unusable": { node: <RegisterLinkUnusableView />, addition: true },
  "register-closed": { node: <RegisterClosedView {...stranger} contact={null} />, addition: true },
  "register-closed-contact": { node: <RegisterClosedView {...stranger} contact={contact} />, addition: true },
  "register-domain": {
    node: address({ link: link("", true), email, problem: { text: registerText.notAllowed, at: "email" } }),
    addition: true,
  },
  "register-no-mail": { node: address({ link: link(), mail: false }), addition: true },
  "register-no-address": {
    node: address({ email: "b.example.com", problem: { text: addressText.wrong, at: "email" } }),
    addition: true,
  },
  "register-limit": { node: address({ email, problem: { text: addressMessage(limit, true) } }), addition: true },
  "register-no-mail-limit": {
    node: address({ link: link(pasted), mail: false, email, problem: { text: addressMessage(limit, false) } }),
    addition: true,
  },
  "register-mail-away": {
    node: address({ email, problem: { text: apiMessage({ kind: "api", code: "mail_unavailable" }) } }),
    addition: true,
  },
  "register-logged-in": { node: address({ loggedInAs: people.A }), addition: true },
  "register-code": { node: code({ mayAgain: false }), addition: true },
  "register-code-again": { node: code({ sentAgain: true, mayAgain: false }), addition: true },
  "register-code-wrong": { node: code({ code: "1234 5678", problem: { text: codeText.wrong } }), addition: true },
  "register-code-over": { node: code({ code: "1234 5678", problem: { text: codeText.over } }), addition: true },
  "register-late": { node: address({ email, problem: { text: codeText.tooLate } }), addition: true },
  "register-name": { node: last(), addition: true },
  "register-name-errors": {
    node: last({ ...typed, password: "x".repeat(6), problem: { text: passwordText.tooShort, atPassword: true } }),
    addition: true,
  },
  "register-taken": { node: last({ ...typed, problem: { text: registerText.taken } }), addition: true },
  "register-busy": { node: last({ ...typed, problem: { text: passwordText.busy } }), addition: true },
};
