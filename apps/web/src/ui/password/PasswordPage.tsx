import { useState } from "react";
import { setPassword } from "../../account";
import { readPasswordLink, toApiFailure } from "../../api";
import { pages } from "../../logic/pages";
import { newPasswordProblem } from "../../logic/password";
import { PageState } from "../parts/PageState";
import { useLoaded } from "../useLoaded";
import { PasswordView, UsedLinkView } from "./PasswordView";

/** Where a password link leads. Without a token somebody has opened the bare address. */
export function PasswordPage({ token }: { token: string | null }) {
  return token ? <SetPassword token={token} /> : <UsedLinkView />;
}

function SetPassword({ token }: { token: string }) {
  const { state } = useLoaded(() => readPasswordLink({ token }));
  const [password, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  /** By somebody else, or in another tab, since the page has opened. */
  const [used, setUsed] = useState(false);

  async function send() {
    setBusy(true);
    setProblem(null);
    try {
      await setPassword(token, password);
      window.location.replace(pages.home);
    } catch (error) {
      const failure = toApiFailure(error);
      if (failure.kind === "api" && failure.code === "not_found") return setUsed(true);
      setProblem(newPasswordProblem(failure, password));
      setBusy(false);
    }
  }

  const isUsed = state.kind === "failed" && state.failure.kind === "api" && state.failure.code === "not_found";
  if (used || isUsed) return <UsedLinkView />;
  if (state.kind !== "loaded") return <PageState {...state} />;
  const { display_name, email } = state.value;
  return (
    <PasswordView
      name={display_name}
      email={email}
      password={password}
      onPassword={setTyped}
      busy={busy}
      problem={problem}
      onSet={() => void send()}
    />
  );
}
