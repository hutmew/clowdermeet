import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { apiMessage, forgotText } from "../../logic/messages";
import { CodeView, type Visitor } from "../register/ProofView";
import { ForgotNoMailView, ForgotPasswordView, ForgotView } from "./ForgotView";

const stranger: Visitor = { next: "/", loggedInAs: null };
const email = "b@example.com";

const address = (visitor: Visitor, typed = "") => (
  <ForgotView {...visitor} email={typed} onEmail={nothing} busy={false} problem={null} onSend={nothing} />
);
const last = (password: string, problem: string | null) => (
  <ForgotPasswordView
    {...stranger}
    email={email}
    password={password}
    onPassword={nothing}
    busy={false}
    problem={problem}
    onSet={nothing}
  />
);

export const views: GalleryViews = {
  forgot: { node: address(stranger), addition: true },
  // From the settings, with the own address.
  "forgot-logged-in": {
    node: address({ next: "/settings", loggedInAs: samples.people.A }, "a@example.com"),
    addition: true,
  },
  "forgot-no-mail": { node: <ForgotNoMailView {...stranger} contact={null} />, addition: true },
  "forgot-no-mail-contact": { node: <ForgotNoMailView {...stranger} contact="admin@example.com" />, addition: true },
  "forgot-code": {
    node: (
      <CodeView
        {...stranger}
        icon="settings"
        text={forgotText.sent(email)}
        onOtherAddress={nothing}
        code={{
          code: "",
          onCode: nothing,
          busy: false,
          problem: null,
          sentAgain: false,
          mayAgain: false,
          onAgain: nothing,
          onSend: nothing,
        }}
      />
    ),
    addition: true,
  },
  "forgot-password": { node: last("", null), addition: true },
  "forgot-password-errors": {
    node: last("x".repeat(15), apiMessage({ kind: "api", code: "weak_password" })),
    addition: true,
  },
};
