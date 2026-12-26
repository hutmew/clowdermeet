import { useState } from "react";
import { createAccount, createPasswordLink, listAccounts, updateAccount } from "../../api";
import type { AccountId, ManagedAccount } from "../../generated/protocol";
import { accountsText, apiMessage } from "../../logic/messages";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { useCopyLink } from "../useCopyLink";
import { useLoaded } from "../useLoaded";
import { AccountsView, type AccountForm } from "./AccountsView";

/** Where administrators make accounts. Everybody else is told that this is not for them. */
export function AccountsPage({ login }: { login: Login }) {
  return login.account.is_admin ? <Accounts login={login} /> : <PageState kind="forbidden" />;
}

type Typed = { email: string; name: string; busy: boolean; problem: string | null };

const empty: Typed = { email: "", name: "", busy: false, problem: null };

const form = (typed: Typed, set: (next: Typed) => void, onSend: () => void): AccountForm => ({
  ...typed,
  onEmail: (email) => set({ ...typed, email }),
  onName: (name) => set({ ...typed, name }),
  onSend,
});

function Accounts({ login }: { login: Login }) {
  const { state, change } = useLoaded(async () => (await listAccounts()).accounts, login.toFailure);
  const [created, setCreated] = useState(empty);
  const [link, setLink] = useState<{ name: string; url: string } | null>(null);
  const [menu, setMenu] = useState<AccountId | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [edited, setEdited] = useState<(Typed & { account: ManagedAccount }) | null>(null);
  const [stopped, setStopped] = useState<{ account: ManagedAccount; busy: boolean; problem: string | null } | null>(null);
  const copy = useCopyLink();

  if (state.kind !== "loaded") return <PageState {...state} />;
  const showChanged = (changed: ManagedAccount) =>
    change((accounts) => accounts.map((account) => (account.id === changed.id ? changed : account)));

  /** Why it did not work. Two accounts cannot have the same address or name. */
  function explain(error: unknown): string {
    const failure = login.toFailure(error);
    return failure.kind === "api" && failure.code === "conflict" ? accountsText.taken : apiMessage(failure);
  }

  async function create() {
    setCreated({ ...created, busy: true, problem: null });
    try {
      const answer = await createAccount({ email: created.email, display_name: created.name });
      setCreated(empty);
      setLink({ name: answer.account.display_name, url: answer.password_link.url });
      change((accounts) => [...accounts, answer.account]);
    } catch (error) {
      const text = explain(error);
      setCreated((typed) => ({ ...typed, busy: false, problem: text }));
    }
  }

  async function makeLink({ id, display_name }: ManagedAccount) {
    setProblem(null);
    try {
      setLink({ name: display_name, url: (await createPasswordLink(id)).url });
    } catch (error) {
      setProblem(apiMessage(login.toFailure(error)));
    }
  }

  async function edit() {
    if (!edited) return;
    const { account, email, name } = edited;
    setEdited({ ...edited, busy: true, problem: null });
    try {
      const changed = await updateAccount(account.id, { email, display_name: name, disabled: account.disabled });
      showChanged(changed);
      if (changed.id === login.account.id) {
        const { id, email, display_name, is_admin } = changed;
        login.onChange({ id, email, display_name, is_admin });
      }
      setEdited(null);
    } catch (error) {
      const text = explain(error);
      setEdited((open) => open && { ...open, busy: false, problem: text });
    }
  }

  async function setDisabled({ id, email, display_name }: ManagedAccount, disabled: boolean) {
    showChanged(await updateAccount(id, { email, display_name, disabled }));
  }

  async function stop() {
    if (!stopped) return;
    setStopped({ ...stopped, busy: true, problem: null });
    try {
      await setDisabled(stopped.account, true);
      setStopped(null);
    } catch (error) {
      const text = apiMessage(login.toFailure(error));
      setStopped((open) => open && { ...open, busy: false, problem: text });
    }
  }

  async function resume(account: ManagedAccount) {
    setProblem(null);
    try {
      await setDisabled(account, false);
    } catch (error) {
      setProblem(apiMessage(login.toFailure(error)));
    }
  }

  return (
    <AccountsView
      account={login.menu}
      ownId={login.account.id}
      create={form(created, setCreated, () => void create())}
      link={link && { ...link, onCopy: () => void copy(link.url) }}
      accounts={state.value}
      problem={problem}
      menu={menu}
      onMenu={setMenu}
      onPasswordLink={(account) => void makeLink(account)}
      onEdit={(account) => {
        setProblem(null);
        setEdited({ ...empty, account, email: account.email, name: account.display_name });
      }}
      onStop={(account) => {
        setProblem(null);
        setStopped({ account, busy: false, problem: null });
      }}
      onResume={(account) => void resume(account)}
      edit={
        edited && {
          ...form(edited, (typed) => setEdited({ ...edited, ...typed }), () => void edit()),
          onCancel: () => setEdited(null),
        }
      }
      stop={
        stopped && {
          name: stopped.account.display_name,
          busy: stopped.busy,
          problem: stopped.problem,
          onConfirm: () => void stop(),
          onCancel: () => setStopped(null),
        }
      }
    />
  );
}
