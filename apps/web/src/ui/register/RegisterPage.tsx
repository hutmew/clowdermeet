import { useState } from "react";
import { register } from "../../account";
import { codeOf, readRegistrationLink, startRegistering, toApiFailure } from "../../api";
import type { ProofToken, RegistrationLinkToken } from "../../generated/protocol";
import { addressMessage, addressText, apiMessage, codeText, passwordText, registerText } from "../../logic/messages";
import { finishAt } from "../../logic/pages";
import { newPasswordProblem } from "../../logic/password";
import { addressProblem, registrationLinkIn, type ProofState } from "../../logic/proof";
import { PageState } from "../parts/PageState";
import { useLoaded } from "../useLoaded";
import { CodeStep } from "./CodeStep";
import type { Visitor } from "./ProofView";
import {
  RegisterClosedView,
  RegisterLinkUnusableView,
  RegisterNameView,
  RegisterView,
  type AddressProblem,
  type NameProblem,
} from "./RegisterView";
import { useProof, useVisit } from "./useProof";

/** The field for a link. Whoever has been told that their address may not register can also try another one. */
type LinkField = "hidden" | "needed" | "optional";

/** Whether somebody can register with it now. That nobody can at all is told by `getLoginOptions`. */
async function works(link: RegistrationLinkToken): Promise<boolean> {
  try {
    await readRegistrationLink({ link });
  } catch (error) {
    const code = codeOf(toApiFailure(error));
    if (code === "not_found") return false;
    if (code !== "registering_closed") throw error;
  }
  return true;
}

/** Making an account. `start` is what this tab has kept, see `readProof`. */
export function RegisterPage({ start }: { start: ProofState }) {
  const [kept, keep] = useProof(start);
  const visit = useVisit();
  const { state: link } = useLoaded(async () => start.step !== "address" || !start.link || (await works(start.link)));
  /** What the server has said since. */
  const [refused, setRefused] = useState<"closed" | "link" | null>(null);
  const [linkField, setLinkField] = useState<LinkField>("hidden");
  const [pasted, setPasted] = useState("");
  /** Why the first step has come again. */
  const [problem, setProblem] = useState<AddressProblem | null>(null);

  if (visit.kind !== "loaded") return <PageState {...visit} />;
  const { options, loggedInAs } = visit.value;
  const visitor = { next: kept.next, loggedInAs };
  if (refused === "closed" || options.registering === "closed") {
    return <RegisterClosedView {...visitor} contact={options.contact} />;
  }
  if (link.kind !== "loaded") return <PageState {...link} />;
  if (refused === "link" || !link.value) return <RegisterLinkUnusableView />;

  function goBack(why: AddressProblem | null, field = linkField) {
    setProblem(why);
    setLinkField(field);
    keep({ step: "address", proof: null });
  }

  const { step, proof } = kept;
  if (step === "code" && proof) {
    return (
      <CodeStep
        visitor={visitor}
        icon="users"
        text={codeText.sent(kept.email)}
        proof={proof}
        sentAt={kept.sentAt}
        keep={keep}
        onBack={goBack}
      />
    );
  }
  if (step === "password" && proof) {
    const onClosed = () => setRefused("closed");
    return <NameStep {...{ visitor, kept, proof, onClosed }} mail={options.mail} onBack={goBack} />;
  }
  const isNeeded = options.registering === "link" && !kept.link;
  return (
    <AddressStep
      visitor={visitor}
      kept={kept}
      keep={keep}
      mail={options.mail}
      linkField={linkField === "hidden" && isNeeded ? "needed" : linkField}
      onLinkField={setLinkField}
      pasted={pasted}
      onPasted={setPasted}
      returnedFor={problem}
      onRefused={setRefused}
    />
  );
}

type AddressStepProps = {
  visitor: Visitor;
  kept: ProofState;
  keep: (change: Partial<ProofState>) => void;
  mail: boolean;
  linkField: LinkField;
  onLinkField: (field: LinkField) => void;
  pasted: string;
  onPasted: (link: string) => void;
  /** Why it has come again. */
  returnedFor: AddressProblem | null;
  onRefused: (why: "closed" | "link") => void;
};

function AddressStep(props: AddressStepProps) {
  const { visitor, kept, keep, mail, linkField, onLinkField, pasted, onPasted, returnedFor, onRefused } = props;
  const [email, setEmail] = useState(kept.email);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState(returnedFor);
  const asksForLink = linkField !== "hidden";

  async function send() {
    const link = asksForLink ? registrationLinkIn(pasted) : kept.link;
    if (asksForLink && !link && pasted.trim()) return setProblem({ text: registerText.notALink, at: "link" });
    const wrong = addressProblem(email, mail);
    if (wrong) return setProblem({ text: addressText[wrong], at: "email" });
    setBusy(true);
    setProblem(null);
    try {
      const { proof, needs_code } = await startRegistering({ email: email.trim(), link });
      // It is still there for whoever comes back to this step.
      onLinkField(linkField);
      keep({ step: needs_code ? "code" : "password", proof, email: email.trim(), link, sentAt: Date.now() });
    } catch (error) {
      const failure = toApiFailure(error);
      const code = codeOf(failure);
      setBusy(false);
      const text = addressMessage(failure, mail);
      switch (code) {
        case "registering_closed":
          return onRefused("closed");
        case "not_found":
          if (!asksForLink) return onRefused("link");
          return setProblem({ text: registerText.pastedUnusable, at: "link" });
        case "link_needed":
          onLinkField("needed");
          return setProblem({ text, at: "link" });
        case "address_not_allowed":
          onLinkField("optional");
          return setProblem({ text, at: "email" });
        case "invalid_request":
          return setProblem({ text, at: "email" });
      }
      setProblem({ text });
    }
  }

  return (
    <RegisterView
      {...visitor}
      email={email}
      onEmail={setEmail}
      link={asksForLink ? { value: pasted, onChange: onPasted, optional: linkField === "optional" } : null}
      mail={mail}
      busy={busy}
      problem={problem}
      onSend={() => void send()}
    />
  );
}

type NameStepProps = {
  visitor: Visitor;
  kept: ProofState;
  proof: ProofToken;
  mail: boolean;
  onBack: (problem: AddressProblem, linkField?: LinkField) => void;
  onClosed: () => void;
};

function NameStep({ visitor, kept, proof, mail, onBack, onClosed }: NameStepProps) {
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<NameProblem | null>(null);

  async function finish() {
    setBusy(true);
    setProblem(null);
    try {
      await register(proof, name, password);
      return finishAt(kept.next);
    } catch (error) {
      setBusy(false);
      const failure = toApiFailure(error);
      const code = codeOf(failure);
      switch (code) {
        case "not_found":
          return onBack({ text: codeText.tooLate });
        case "registering_closed":
          return onClosed();
        case "link_needed":
        case "address_not_allowed":
          if (kept.link) return setProblem({ text: registerText.linkGone });
          return code === "link_needed"
            ? onBack({ text: registerText.linkNeeded }, "needed")
            : onBack({ text: registerText.notAllowed }, "optional");
        case "address_taken":
          // With mail it is their own, and they can log in. Without it somebody may only have mistyped theirs.
          if (!mail) return onBack({ text: apiMessage(failure), at: "email" });
          break;
        case "too_many_attempts":
          return setProblem({ text: passwordText.busy });
      }
      const text = newPasswordProblem(failure, password);
      setProblem({ text, atPassword: code === "weak_password" || text === passwordText.tooShort });
    }
  }

  return (
    <RegisterNameView
      {...visitor}
      email={kept.email}
      name={name}
      onName={setName}
      password={password}
      onPassword={setPassword}
      busy={busy}
      problem={problem}
      onFinish={() => void finish()}
    />
  );
}
