import { useEffect, useState } from "react";
import {
  changePassword,
  codeOf,
  endLogin,
  endOtherLogins,
  getOwnServices,
  listLogins,
  startNewEmail,
  updateOwnAccount,
} from "../../api";
import type { LoginId } from "../../generated/protocol";
import { addressMessage, apiMessage, passwordText, settingsText } from "../../logic/messages";
import { keepNewEmail } from "../../logic/pages";
import { newPasswordProblem } from "../../logic/password";
import { readNewEmail } from "../../logic/proof";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { useSay } from "../parts/Toast";
import { Services } from "../services/Services";
import { useLoaded } from "../useLoaded";
import { useLoginOptions } from "../useLoginOptions";
import { EmailDialog, type Sent } from "./EmailDialog";
import { SettingsView } from "./SettingsView";

async function load() {
  const [{ logins }, services] = await Promise.all([listLogins(), getOwnServices()]);
  return { logins, services };
}

/** What somebody changes about their own account. */
export function SettingsPage({ login }: { login: Login }) {
  const { state, refresh, change } = useLoaded(load, login.toFailure);
  const name = useName(login);
  const { dialog, ...email } = useEmail(login);
  const password = usePassword(login, refresh);
  const logins = useLogins(login, refresh);
  if (state.kind !== "loaded") return <PageState {...state} />;
  return (
    <SettingsView
      account={login.menu}
      name={name}
      email={email}
      password={password}
      services={
        <Services
          login={login}
          shared={false}
          settings={state.value.services}
          onChange={(services) => change((all) => ({ ...all, services }))}
          refresh={() => void refresh()}
        />
      }
      logins={{ list: state.value.logins, ...logins }}
      dialog={dialog}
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
      setProblem(apiMessage(toFailure(error)));
    }
    setSaving(false);
  }

  return { value, onChange: setValue, saving, problem, onSave: () => void save() };
}

function useEmail(login: Login) {
  const { id, email, email_proven } = login.account;
  const mail = useLoginOptions()?.mail;
  const [open, setOpen] = useState<{ own: boolean; start: Sent | null } | null>(() => {
    const start = readNewEmail(window.history.state, id);
    return start && { own: start.own, start };
  });
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // Nor does anything stay of somebody else who has not come to the end here.
  useEffect(() => {
    if (!open) keepNewEmail(null);
  }, [open]);

  /** The dialog opens once the server has taken the mail. */
  async function confirm() {
    setSending(true);
    setProblem(null);
    try {
      const { proof } = await startNewEmail(email, null);
      setOpen((open) => open ?? { own: true, start: { proof, email, sentAt: Date.now() } });
    } catch (error) {
      setProblem(addressMessage(login.toFailure(error), true));
    }
    setSending(false);
  }

  return {
    address: email,
    proven: email_proven,
    // Until the server has said so, nobody can press what needs it.
    mail: mail ?? false,
    sending,
    problem,
    onConfirm: () => void confirm(),
    onChange: () => {
      setProblem(null);
      setOpen({ own: false, start: null });
    },
    dialog: open && (
      <EmailDialog
        login={login}
        mail={mail ?? true}
        own={open.own}
        start={open.start}
        // An answer that comes late does not close the next one.
        onClose={() => setOpen((now) => (now === open ? null : now))}
        onOver={(why) => {
          setOpen(null);
          setProblem(why);
        }}
      />
    ),
  };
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
