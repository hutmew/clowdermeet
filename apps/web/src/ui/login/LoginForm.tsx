import { useState } from "react";
import { logIn } from "../../account";
import { toApiFailure } from "../../api";
import type { Account } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { useLoginOptions } from "../useLoginOptions";
import { LoginView, type LoginFormProps } from "./LoginView";

type Props = { onLoggedIn: (account: Account) => void };

/** On a page of its own, in place of the one that needs a login. */
export function LoginForm({ onLoggedIn }: Props) {
  return <LoginView {...useLoginForm(onLoggedIn)} />;
}

/** What the form needs wherever it stands. */
export function useLoginForm(onLoggedIn: Props["onLoggedIn"]): LoginFormProps {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const closed = useLoginOptions()?.registering === "closed";

  async function send() {
    setBusy(true);
    setProblem(null);
    try {
      onLoggedIn(await logIn(email, password));
      // Where the form can come back it does not keep it.
      setPassword("");
    } catch (error) {
      setProblem(apiMessage(toApiFailure(error)));
    }
    setBusy(false);
  }

  return {
    email,
    onEmail: setEmail,
    password,
    onPassword: setPassword,
    busy,
    problem,
    closed,
    onLogin: () => void send(),
  };
}
