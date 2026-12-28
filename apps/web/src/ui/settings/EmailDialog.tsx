import { useEffect, useState } from "react";
import { finishNewEmail, startNewEmail, type ApiFailure } from "../../api";
import type { Account } from "../../generated/protocol";
import { addressMessage, addressText, codeText, emailText, passwordText } from "../../logic/messages";
import { keepNewEmail } from "../../logic/pages";
import { addressProblem, type NewEmailState } from "../../logic/proof";
import type { Login } from "../login/LoginGate";
import { Dialog } from "../parts/Dialog";
import { useSay } from "../parts/Toast";
import { useCode } from "../useCode";
import { EmailCodeForm, NewEmailForm, type EmailProblem } from "./EmailForms";

/** A mail with a code is on its way to this address. */
export type Sent = Pick<NewEmailState, "proof" | "email" | "sentAt">;

type Props = {
  login: Login;
  /** Whether this server sends mail. */
  mail: boolean;
  /** For proving the address that is there. The mail has gone out before the dialog opens. */
  own: boolean;
  /** For beginning at the code. */
  start: Sent | null;
  onClose: () => void;
  /** The own address could not be proven with this mail. There is no first step to go back to. */
  onOver: (why: string) => void;
};

/** Another address for the own account, or proving the one that it has. */
export function EmailDialog({ login, mail, own, start, onClose, onOver }: Props) {
  const say = useSay();
  const [email, setEmail] = useState(start && !own ? start.email : "");
  const [sent, setSent] = useState(start);
  /** Why the first step has come again. */
  const [problem, setProblem] = useState<EmailProblem | null>(null);
  const { id } = login.account;
  // A reload is at the code again. Whoever shows the dialog ends this with it.
  useEffect(() => keepNewEmail(sent && { ...sent, own, account: id }), [sent, own, id]);

  /** The address counts, also if somebody has closed the dialog before the answer came. */
  function changed(account: Account) {
    login.onChange(account);
    say(own ? emailText.confirmed : emailText.changed);
  }

  function goBack(why: EmailProblem) {
    if (own) return onOver(why.text);
    setProblem(why);
    setSent(null);
  }

  return (
    <Dialog
      title={own ? emailText.confirmTitle : emailText.title}
      // The next mail could only be asked for a minute later, and the code of this one would be worth nothing.
      staysOpen={sent !== null}
      onClose={onClose}
    >
      {sent ? (
        <CodeStep {...{ login, sent, own, changed, onClose }} onSent={setSent} onBack={goBack} />
      ) : (
        <AddressStep {...{ login, mail, email, changed, onClose }} start={problem} onEmail={setEmail} onSent={setSent} />
      )}
    </Dialog>
  );
}

function explain(failure: ApiFailure, mail: boolean): EmailProblem {
  const code = failure.kind === "api" && failure.code;
  if (code === "login_failed") return { at: "password", text: passwordText.wrongCurrent };
  if (code === "address_taken") return { at: "email", text: emailText.taken };
  return { at: code === "invalid_request" ? "email" : undefined, text: addressMessage(failure, mail) };
}

type StepProps = {
  login: Login;
  changed: (account: Account) => void;
  onSent: (sent: Sent) => void;
  onClose: () => void;
};

type AddressStepProps = StepProps & {
  mail: boolean;
  email: string;
  onEmail: (email: string) => void;
  start: EmailProblem | null;
};

function AddressStep({ login, mail, email, onEmail, start, changed, onSent, onClose }: AddressStepProps) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState(start);

  async function send() {
    const wrong = addressProblem(email, mail);
    if (wrong) return setProblem({ at: "email", text: addressText[wrong] });
    setBusy(true);
    setProblem(null);
    try {
      const { proof, needs_code } = await startNewEmail(email.trim(), password);
      if (needs_code) return onSent({ proof, email: email.trim(), sentAt: Date.now() });
      changed(await finishNewEmail({ proof, code: null }));
      onClose();
    } catch (error) {
      setProblem(explain(login.toFailure(error), mail));
      setBusy(false);
    }
  }

  return (
    <NewEmailForm
      ownEmail={login.account.email}
      mail={mail}
      email={email}
      onEmail={onEmail}
      password={password}
      onPassword={setPassword}
      busy={busy}
      problem={problem}
      onSend={() => void send()}
    />
  );
}

type CodeStepProps = StepProps & { sent: Sent; own: boolean; onBack: (why: EmailProblem) => void };

function CodeStep({ login, sent, own, changed, onSent, onBack, onClose }: CodeStepProps) {
  async function check(code: string) {
    try {
      changed(await finishNewEmail({ proof: sent.proof, code }));
    } catch (error) {
      const why = explain(login.toFailure(error), true);
      // Somebody was quicker. Only another address helps.
      if (why.at === "email") onBack(why);
      throw error;
    }
  }

  const code = useCode({
    proof: sent.proof,
    sentAt: sent.sentAt,
    onSent: (sentAt) => onSent({ ...sent, sentAt }),
    check,
    onProven: onClose,
    onTooLate: () => onBack({ text: codeText.tooLate }),
    toFailure: login.toFailure,
  });
  return <EmailCodeForm email={sent.email} own={own} code={code} onCancel={onClose} />;
}
