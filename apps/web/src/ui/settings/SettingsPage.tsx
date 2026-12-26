import { useState } from "react";
import { changePassword, endLogin, endOtherLogins, listLogins, updateOwnAccount, type ApiFailure } from "../../api";
import type { LoginId } from "../../generated/protocol";
import { apiMessage, passwordText, settingsText } from "../../logic/messages";
import { newPasswordProblem } from "../../logic/password";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { useSay } from "../parts/Toast";
import { useLoaded } from "../useLoaded";
import { SettingsView } from "./SettingsView";

const codeOf = (failure: ApiFailure) => (failure.kind === "api" ? failure.code : null);

/** What somebody changes about their own account. */
export function SettingsPage({ login }: { login: Login }) {
  const { state, refresh } = useLoaded(async () => (await listLogins()).logins, login.toFailure);
  const name = useName(login);
  const password = usePassword(login, refresh);
  const logins = useLogins(login, refresh);
  if (state.kind !== "loaded") return <PageState {...state} />;
  return (
    <SettingsView
      account={login.menu}
      name={name}
      email={login.account.email}
      password={password}
      logins={{ list: state.value, ...logins }}
    />
  );
}

function useName({ account, onChange, toFailure }: Login) {
  const say = useSay();
  const [value, setValue] = useState(account.display_name);
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  async function save() {
    setSaving(true);
    setProblem(null);
    try {
      const changed = await updateOwnAccount({ display_name: value });
      setValue(changed.display_name);
      onChange(changed);
      say(settingsText.nameSaved);
    } catch (error) {
      const failure = toFailure(error);
      setProblem(codeOf(failure) === "conflict" ? settingsText.nameTaken : apiMessage(failure));
    }
    setSaving(false);
  }

  return { value, onChange: setValue, saving, problem, onSave: () => void save() };
}

function usePassword({ toFailure }: Login, refreshLogins: () => Promise<void>) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [changed, setChanged] = useState(false);

  async function save() {
    setSaving(true);
    setProblem(null);
    setChanged(false);
    try {
      await changePassword({ current, new: next });
      setCurrent("");
      setNext("");
      setChanged(true);
      void refreshLogins();
    } catch (error) {
      const failure = toFailure(error);
      const isWrong = codeOf(failure) === "login_failed";
      setProblem(isWrong ? passwordText.wrongCurrent : newPasswordProblem(failure, next));
    }
    setSaving(false);
  }

  return {
    current,
    onCurrent: setCurrent,
    next,
    onNext: setNext,
    saving,
    problem,
    changed,
    onSave: () => void save(),
  };
}

function useLogins({ toFailure }: Login, refresh: () => Promise<void>) {
  const say = useSay();
  const [problem, setProblem] = useState<string | null>(null);
  const [question, setQuestion] = useState<{ busy: boolean; problem: string | null } | null>(null);

  async function done() {
    say(settingsText.loginEnded);
    await refresh();
  }

  async function end(id: LoginId) {
    setProblem(null);
    try {
      await endLogin(id);
      await done();
    } catch (error) {
      const failure = toFailure(error);
      // It has ended by itself meanwhile.
      if (codeOf(failure) === "not_found") return done();
      setProblem(apiMessage(failure));
    }
  }

  async function endOthers() {
    setQuestion({ busy: true, problem: null });
    try {
      await endOtherLogins();
      setQuestion(null);
      await done();
    } catch (error) {
      const text = apiMessage(toFailure(error));
      setQuestion((open) => open && { busy: false, problem: text });
    }
  }

  return {
    problem,
    onEnd: (id: LoginId) => void end(id),
    onEndOthers: () => setQuestion({ busy: false, problem: null }),
    question: question && { ...question, onConfirm: () => void endOthers(), onCancel: () => setQuestion(null) },
  };
}
