import { nothing, type GalleryViews } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type { LoginEntry } from "../../generated/protocol";
import { passwordText, settingsText } from "../../logic/messages";
import { account } from "../meeting/sample";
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

type Changes = {
  name?: Partial<Props["name"]>;
  password?: Partial<Props["password"]>;
  logins?: Partial<Props["logins"]>;
};
const settings = ({ name, password, logins }: Changes = {}) => (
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
    email="a@example.com"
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
    logins={{
      list: [here, app, phone],
      problem: null,
      onEnd: nothing,
      onEndOthers: nothing,
      question: null,
      ...logins,
    }}
  />
);

const many = Array.from({ length: 12 }, (_, i) =>
  login(i + 3, ["Edge / Windows", "Firefox / Linux", "Safari / iPad", "ブラウザ"][i % 4]!, i * 2 + 4),
);
const typed = { current: "x".repeat(16), next: "x".repeat(16) };

export const views: GalleryViews = {
  settings: { node: settings(), addition: true },
  "settings-narrow": { node: settings(), addition: true },
  "settings-errors": {
    node: settings({
      name: { value: samples.people.B, problem: settingsText.nameTaken },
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
  "settings-end-others": {
    node: settings({ logins: { question: { busy: false, problem: null, onConfirm: nothing, onCancel: nothing } } }),
    addition: true,
  },
};
