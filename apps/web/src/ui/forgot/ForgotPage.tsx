import { useState } from "react";
import { resetPassword } from "../../account";
import { codeOf, startPasswordReset, toApiFailure } from "../../api";
import type { ProofToken } from "../../generated/protocol";
import { addressMessage, addressText, codeText, forgotText, passwordText } from "../../logic/messages";
import { finishAt } from "../../logic/pages";
import { newPasswordProblem } from "../../logic/password";
import { addressProblem, type ProofState } from "../../logic/proof";
import { PageState } from "../parts/PageState";
import { CodeStep } from "../register/CodeStep";
import type { Visitor } from "../register/ProofView";
import { useProof, useVisit } from "../register/useProof";
import { ForgotNoMailView, ForgotPasswordView, ForgotView, type AddressProblem } from "./ForgotView";

/** A new password for whoever has forgotten theirs. `start` is what this tab has kept, see `readProof`. */
export function ForgotPage({ start }: { start: ProofState }) {
  const [kept, keep] = useProof(start);
  const visit = useVisit();
  /** Why the first step has come again. */
  const [problem, setProblem] = useState<AddressProblem | null>(null);

  if (visit.kind !== "loaded") return <PageState {...visit} />;
  const { options, loggedInAs } = visit.value;
  const visitor = { next: kept.next, loggedInAs };
  if (!options.mail) return <ForgotNoMailView {...visitor} contact={options.contact} />;

  function goBack(why: AddressProblem | null) {
    setProblem(why);
    keep({ step: "address", proof: null });
  }

  const { step, proof } = kept;
  if (step === "code" && proof) {
    return (
      <CodeStep
        visitor={visitor}
        icon="settings"
        text={forgotText.sent(kept.email)}
        proof={proof}
        sentAt={kept.sentAt}
        keep={keep}
        onBack={goBack}
      />
    );
  }
  if (step === "password" && proof) {
    return <PasswordStep visitor={visitor} kept={kept} proof={proof} onBack={goBack} />;
  }
  return <AddressStep visitor={visitor} kept={kept} keep={keep} returnedFor={problem} />;
}

type AddressStepProps = {
  visitor: Visitor;
  kept: ProofState;
  keep: (change: Partial<ProofState>) => void;
  /** Why it has come again. */
  returnedFor: AddressProblem | null;
};

function AddressStep({ visitor, kept, keep, returnedFor }: AddressStepProps) {
  const [email, setEmail] = useState(kept.email);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState(returnedFor);

  async function send() {
    const wrong = addressProblem(email, true);
    if (wrong) return setProblem({ text: addressText[wrong], atEmail: true });
    setBusy(true);
    setProblem(null);
    try {
      const { proof } = await startPasswordReset(email.trim());
      keep({ step: "code", proof, email: email.trim(), sentAt: Date.now() });
    } catch (error) {
      const failure = toApiFailure(error);
      setBusy(false);
      setProblem({ text: addressMessage(failure, true), atEmail: codeOf(failure) === "invalid_request" });
    }
  }

  return (
    <ForgotView {...visitor} email={email} onEmail={setEmail} busy={busy} problem={problem} onSend={() => void send()} />
  );
}

type PasswordStepProps = {
  visitor: Visitor;
  kept: ProofState;
  proof: ProofToken;
  onBack: (problem: AddressProblem) => void;
};

function PasswordStep({ visitor, kept, proof, onBack }: PasswordStepProps) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  async function send() {
    setBusy(true);
    setProblem(null);
    try {
      await resetPassword(proof, password);
      return finishAt(kept.next);
    } catch (error) {
      const failure = toApiFailure(error);
      const code = codeOf(failure);
      setBusy(false);
      if (code === "not_found") return onBack({ text: codeText.tooLate });
      setProblem(code === "too_many_attempts" ? passwordText.busy : newPasswordProblem(failure, password));
    }
  }

  return (
    <ForgotPasswordView
      {...visitor}
      email={kept.email}
      password={password}
      onPassword={setPassword}
      busy={busy}
      problem={problem}
      onSet={() => void send()}
    />
  );
}
