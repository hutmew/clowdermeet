import { nothing, type GalleryViews } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type { LoginEntry } from "../../generated/protocol";
import { apiMessage, emailText, passwordText, tooOften } from "../../logic/messages";
import { account } from "../meeting/sample";
import { Dialog } from "../parts/Dialog";
import { own } from "../services/services.gallery";
import { EmailCodeForm, NewEmailForm } from "./EmailForms";
import { SettingsView } from "./SettingsView";

type Props = Parameters<typeof SettingsView>[0];

const day = 86_400_000;
const login = (id: number, label: string, days: number, more: Partial<LoginEntry> = {}): LoginEntry => ({
  id: String(id),
  kind: "browser",
  label,
  created_at: now - (days + 2) * day,
  last_used_at: now - days * day - id * 600_000,
  current: false,
  ...more,
});
const here = login(0, "Chrome / macOS", 0, { current: true });
const app = login(1, "clowdermeet アプリ", 0, { kind: "app" });
const phone = login(2, "Safari / iPhone", 3);

const ownEmail = "a@example.com";

type Changes = Pick<Props, "dialog"> & {
  services?: Props["services"];
  name?: Partial<Props["name"]>;
  email?: Partial<Props["email"]>;
  password?: Partial<Props["password"]>;
  logins?: Partial<Props["logins"]>;
};
const settings = ({ name, email, password, services = own.nothing, logins, dialog }: Changes = {}) => (
  <SettingsView
    account={account()}
    name={{
      value: samples.people.A,
      onChange: nothing,
      saving: false,
      problem: null,
      onSave: nothing,
      ...name,
    }}
    email={{
      address: ownEmail,
      proven: true,
      mail: true,
      sending: false,
      problem: null,
      onConfirm: nothing,
      onChange: nothing,
      ...email,
    }}
    password={{
      current: "",
      onCurrent: nothing,
      next: "",
      onNext: nothing,
      saving: false,
      problem: null,
      changed: false,
      onSave: nothing,
      ...password,
    }}
    services={services}
    logins={{
      list: [here, app, phone],
      problem: null,
      onEnd: nothing,
      onEndOthers: nothing,
      question: null,
      ...logins,
    }}
    dialog={dialog}
  />
);

const newEmail = (more: Partial<Parameters<typeof NewEmailForm>[0]> = {}) => (
  <Dialog title={emailText.title} onClose={nothing}>
    <NewEmailForm
      ownEmail={ownEmail}
      mail
      email=""
      onEmail={nothing}
      password=""
      onPassword={nothing}
      busy={false}
      problem={null}
      onSend={nothing}
      {...more}
    />
  </Dialog>
);

const code = {
  code: "",
  onCode: nothing,
  busy: false,
  problem: null,
  sentAgain: false,
  mayAgain: false,
  onAgain: nothing,
  onSend: nothing,
};

const many = Array.from({ length: 12 }, (_, i) =>
  login(i + 3, ["Edge / Windows", "Firefox / Linux", "Safari / iPad", "ブラウザ"][i % 4]!, i * 2 + 4),
);
const typed = { current: "x".repeat(16), next: "x".repeat(16) };
const unproven = { proven: false };

const showServices = () =>
  document.querySelector("[role=group]")?.closest("section")?.scrollIntoView({ block: "center" });

export const views: GalleryViews = {
  settings: { node: settings(), addition: true },
  "settings-narrow": { node: settings(), addition: true },
  "settings-errors": {
    node: settings({
      name: { value: samples.people.B, problem: apiMessage({ kind: "api", code: "invalid_request" }) },
      password: { ...typed, problem: passwordText.wrongCurrent },
    }),
    addition: true,
  },
  "settings-changed": { node: settings({ password: { changed: true }, logins: { list: [here] } }), addition: true },
  "settings-many": {
    node: settings({ logins: { list: [here, app, phone, ...many] } }),
    after: () => document.getElementById("root")?.scrollTo(0, 10_000),
    addition: true,
  },
  "settings-unproven": { node: settings({ email: unproven }), addition: true },
  "settings-unproven-refused": {
    node: settings({ email: { ...unproven, problem: tooOften.minute } }),
    addition: true,
  },
  "settings-email": { node: settings({ dialog: newEmail() }), addition: true },
  "settings-email-errors": {
    node: settings({
      dialog: newEmail({
        email: "aa@example.com",
        password: typed.current,
        problem: { at: "password", text: passwordText.wrongCurrent },
      }),
    }),
    addition: true,
  },
  "settings-email-code": {
    node: settings({
      dialog: (
        <Dialog title={emailText.title} onClose={nothing}>
          <EmailCodeForm email="aa@example.com" own={false} code={code} onCancel={nothing} />
        </Dialog>
      ),
    }),
    addition: true,
  },
  "settings-email-no-mail": {
    node: settings({ email: { ...unproven, mail: false }, dialog: newEmail({ mail: false }) }),
    addition: true,
  },
  "settings-services": { node: settings({ services: own.saved }), after: showServices, addition: true },
  "settings-services-fixed": { node: settings({ services: own.fixed }), after: showServices, addition: true },
  "settings-services-key": { node: settings({ services: own.key }), addition: true },
  "settings-services-password": { node: settings({ services: own.password }), addition: true },
  "settings-services-remove": { node: settings({ services: own.remove }), addition: true },
  "settings-end-others": {
    node: settings({ logins: { question: { busy: false, problem: null, onConfirm: nothing, onCancel: nothing } } }),
    addition: true,
  },
};
