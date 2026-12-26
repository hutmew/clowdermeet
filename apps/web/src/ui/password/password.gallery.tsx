import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { apiMessage, passwordText } from "../../logic/messages";
import { PasswordView, UsedLinkView } from "./PasswordView";

const password = (more: Partial<Parameters<typeof PasswordView>[0]> = {}) => (
  <PasswordView
    name={samples.people.B}
    email="b@example.com"
    password=""
    onPassword={nothing}
    busy={false}
    problem={null}
    onSet={nothing}
    {...more}
  />
);

export const views: GalleryViews = {
  password: { node: password(), addition: true },
  "password-narrow": { node: password(), addition: true },
  "password-short": { node: password({ password: "x".repeat(6), problem: passwordText.tooShort }), addition: true },
  "password-weak": {
    node: password({ password: "x".repeat(15), problem: apiMessage({ kind: "api", code: "weak_password" }) }),
    addition: true,
  },
  "password-used": { node: <UsedLinkView />, addition: true },
};
