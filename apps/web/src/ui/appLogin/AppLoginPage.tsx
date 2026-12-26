import { useEffect, useState } from "react";
import { approveAppLogin } from "../../api";
import { answerAddress, type AppLogin } from "../../logic/appLogin";
import { apiMessage } from "../../logic/messages";
import type { Login } from "../login/LoginGate";
import { AppLoginView } from "./AppLoginView";

type Props = { login: Login; request: AppLogin };

/** Asks whether the desktop app may log in with the account of this browser. Nothing happens without a press. */
export function AppLoginPage({ login, request }: Props) {
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    // Somebody has come back because the app no longer waits, and the browser shows this page as it was.
    const again = () => setBusy(false);
    window.addEventListener("pageshow", again);
    return () => window.removeEventListener("pageshow", again);
  }, []);

  async function allow() {
    setBusy(true);
    setProblem(null);
    try {
      const { code } = await approveAppLogin({ challenge: request.challenge });
      window.location.assign(answerAddress(request, code));
    } catch (error) {
      setProblem(apiMessage(login.toFailure(error)));
      setBusy(false);
    }
  }

  if (refused) return <AppLoginView kind="refused" />;
  return (
    <AppLoginView
      kind="ask"
      name={login.account.display_name}
      busy={busy}
      problem={problem}
      onAllow={() => void allow()}
      onRefuse={() => setRefused(true)}
      onOtherAccount={login.onLogInAgain}
    />
  );
}
