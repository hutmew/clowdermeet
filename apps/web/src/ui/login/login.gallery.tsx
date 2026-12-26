import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { apiMessage } from "../../logic/messages";
import { guest } from "../prejoin/sample";
import { LoginDialog, LoginView, type LoginFormProps } from "./LoginView";
import { OtherAccountView } from "./OtherAccountView";

const { people } = samples;

const form = (more: Partial<LoginFormProps> = {}): LoginFormProps => ({
  email: "",
  onEmail: nothing,
  password: "",
  onPassword: nothing,
  busy: false,
  problem: null,
  onLogin: nothing,
  ...more,
});
/** Not a password of anybody: only the dots are seen. */
const typed = { email: "a@example.com", password: "x".repeat(18) };
const failed = (code: "login_failed" | "too_many_attempts") => apiMessage({ kind: "api", code });

export const views: GalleryViews = {
  login: { node: <LoginView {...form()} />, addition: true },
  "login-narrow": { node: <LoginView {...form()} />, addition: true },
  "login-error": {
    node: <LoginView {...form({ ...typed, problem: failed("login_failed") })} />,
    addition: true,
  },
  "login-wait": {
    node: <LoginView {...form({ ...typed, problem: failed("too_many_attempts") })} />,
    addition: true,
  },
  "login-busy": { node: <LoginView {...form({ ...typed, busy: true })} />, addition: true },
  "login-dialog": {
    node: (
      <>
        {guest()}
        <LoginDialog form={form()} onClose={nothing} />
      </>
    ),
    addition: true,
  },
  "login-dialog-stranger": {
    node: (
      <>
        {guest({ loggedInAs: people.C, displayName: people.C })}
        <LoginDialog stranger={{ name: people.C, onOtherAccount: nothing }} onClose={nothing} />
      </>
    ),
    addition: true,
  },
  "other-account": {
    node: <OtherAccountView name={people.B} onOtherAccount={nothing} onShowAnyway={nothing} />,
    addition: true,
  },
};
