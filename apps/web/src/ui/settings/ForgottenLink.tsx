import { loginText } from "../../logic/messages";
import { linkWith, pages } from "../../logic/pages";
import { thisPage } from "../../logic/proof";

/**
 * Below a field for the present password. Whoever is logged in and has forgotten it gets a new one with a code, and is
 * here again afterwards.
 */
export function ForgottenLink({ email }: { email: string }) {
  return (
    <a className="btn add sm fit" {...linkWith(pages.forgot, { next: thisPage(), email })}>
      {loginText.forgotten}
    </a>
  );
}
