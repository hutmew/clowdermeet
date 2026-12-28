import { useRef, useState } from "react";
import {
  createRegistrationLink,
  endRegistrationLink,
  getRegistering,
  listAccounts,
  listRegistrationLinks,
  setRegistering,
  updateAccount,
} from "../../api";
import type {
  AccountId,
  ManagedAccount,
  RegisteringChange,
  RegisteringSettings,
  RegistrationLinkCreated,
  RegistrationLinkEntry,
  RegistrationLinkId,
  WhoMayRegister,
} from "../../generated/protocol";
import { accountsText, apiMessage, linksText, passwordText, registeringText } from "../../logic/messages";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { useSay } from "../parts/Toast";
import { useCopyLink } from "../useCopyLink";
import { useInTurn } from "../useInTurn";
import { useLoaded } from "../useLoaded";
import { AccountsView, type AccountsQuestion, type Step } from "./AccountsView";
import type { Uses } from "./LinksCard";

/** Where administrators say who may register, and see who has. Everybody else is told that this is not for them. */
export function AccountsPage({ login }: { login: Login }) {
  return login.account.is_admin ? <Loading login={login} /> : <PageState kind="forbidden" />;
}

/** What the three cards show. */
type Everything = { registering: RegisteringSettings; links: RegistrationLinkEntry[]; accounts: ManagedAccount[] };

async function load(): Promise<Everything> {
  const [registering, { links }, { accounts }] = await Promise.all([
    getRegistering(),
    listRegistrationLinks(),
    listAccounts(),
  ]);
  return { registering, links, accounts };
}

function Loading({ login }: { login: Login }) {
  const { state, refresh, change } = useLoaded(load, login.toFailure);
  if (state.kind !== "loaded") return <PageState {...state} />;
  return (
    <Accounts
      login={login}
      everything={state.value}
      onChange={(part) => change((everything) => ({ ...everything, ...part(everything) }))}
      refresh={() => void refresh()}
    />
  );
}

type Props = {
  login: Login;
  everything: Everything;
  /** `part` is what is new. */
  onChange: (part: (everything: Everything) => Partial<Everything>) => void;
  refresh: () => void;
};

function Accounts(props: Props) {
  const { login, everything } = props;
  const { asked, ...registering } = useRegistering(props);
  const links = useLinks(props);
  const { question, ...accounts } = useAccounts(props);
  return (
    <AccountsView
      account={login.menu}
      ownId={login.account.id}
      registering={registering}
      links={links}
      accounts={everything.accounts}
      question={asked ?? question}
      {...accounts}
    />
  );
}

/** Why something did not work. Whoever is no administrator any more sees that in place of the page. */
function explainer({ login, refresh }: Props) {
  return (error: unknown) => {
    const failure = login.toFailure(error);
    const code = failure.kind === "api" && failure.code;
    if (code === "forbidden") refresh();
    return { code, text: apiMessage(failure) };
  };
}

// MAX_DOMAINS and MAX_REGISTRATION_LINKS in crates/protocol/src/registering.rs. The texts name them too.
const maxDomains = 20;
const maxLinks = 50;

function useRegistering(props: Props) {
  const { everything, onChange } = props;
  const { who, domains, mail } = everything.registering;
  const say = useSay();
  const explain = explainer(props);
  const inTurn = useInTurn();
  /** What the server has, also before the page shows it. */
  const saved = useRef(everything.registering);
  /** Pressed, and not saved yet. */
  const [pressed, setPressed] = useState<WhoMayRegister | null>(null);
  const [typed, setTyped] = useState(domains.join(" "));
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<{ text: string; atField?: boolean } | null>(null);
  /** Whether everybody may register: whether that is asked now, and how far it is. */
  const [asked, setAsked] = useState<{ busy: boolean; problem: string | null } | null>(null);

  /** `next` makes the new setting from the one that the change before has left. */
  const save = (next: (now: RegisteringSettings) => RegisteringChange) =>
    inTurn(async () => {
      const wanted = next(saved.current);
      // Whoever has only looked at the field for the domains goes back to what counts all the time.
      if (wanted.who === saved.current.who && wanted.domains === saved.current.domains) return;
      const registering = await setRegistering(wanted);
      saved.current = registering;
      onChange(() => ({ registering }));
      say(registeringText.changed);
    });

  async function press(who: WhoMayRegister) {
    setProblem(null);
    if (who === "anybody") return setAsked({ busy: false, problem: null });
    setPressed(who);
    // The first ones are typed before it is saved.
    if (who === "domains" && saved.current.domains.length === 0) return;
    try {
      await save(({ domains }) => ({ who, domains }));
    } catch (error) {
      setProblem({ text: explain(error).text });
    }
    setPressed((now) => (now === who ? null : now));
  }

  async function letAnybody() {
    setAsked({ busy: true, problem: null });
    try {
      await save(({ domains }) => ({ who: "anybody", domains }));
      setPressed(null);
      setAsked(null);
    } catch (error) {
      const { text } = explain(error);
      setAsked((open) => open && { busy: false, problem: text });
    }
  }

  async function saveDomains() {
    const domains = [...new Set(typed.toLowerCase().split(/[\s,、，]+/).filter(Boolean))];
    if (domains.length === 0) return setProblem({ text: registeringText.noDomain, atField: true });
    if (domains.length > maxDomains) return setProblem({ text: registeringText.tooManyDomains, atField: true });
    setSaving(true);
    setProblem(null);
    try {
      await save(() => ({ who: "domains", domains }));
      setTyped(saved.current.domains.join(" "));
      setPressed(null);
    } catch (error) {
      const { code, text } = explain(error);
      const isNone = code === "invalid_request";
      setProblem(isNone ? { text: registeringText.notADomain, atField: true } : { text });
    }
    setSaving(false);
  }

  const question: AccountsQuestion | null = asked && {
    step: "anybody",
    ...asked,
    onConfirm: () => void letAnybody(),
    onCancel: () => {
      setAsked(null);
      // Also if they have come by the domains, of which there is none yet.
      setPressed(null);
    },
  };
  return {
    who: pressed ?? who,
    onWho: (who: WhoMayRegister) => void press(who),
    mail,
    domains: typed,
    onDomains: setTyped,
    saving,
    asking: asked !== null,
    problem,
    onSave: () => void saveDomains(),
    asked: question,
  };
}

function useLinks(props: Props) {
  const { everything, onChange, refresh } = props;
  const { links, registering } = everything;
  const say = useSay();
  const copy = useCopyLink();
  const explain = explainer(props);
  const [uses, setUses] = useState<Uses>(1);
  const [making, setMaking] = useState(false);
  const [made, setMade] = useState<RegistrationLinkCreated | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** The server has as many as it takes. Others may have made some that this page does not know yet. */
  const [refused, setRefused] = useState(false);

  async function make() {
    setMaking(true);
    setProblem(null);
    try {
      const made = await createRegistrationLink({ max_uses: uses });
      onChange(({ links }) => ({ links: [made.link, ...links] }));
      setMade(made);
    } catch (error) {
      const { code, text } = explain(error);
      if (code === "conflict") {
        setRefused(true);
        refresh();
      } else {
        setProblem(text);
      }
    }
    setMaking(false);
  }

  async function end(id: RegistrationLinkId) {
    setProblem(null);
    try {
      await endRegistrationLink(id);
      onChange(({ links }) => ({ links: links.filter((link) => link.id !== id) }));
      setMade((made) => (made?.link.id === id ? null : made));
      setRefused(false);
      say(linksText.ended);
    } catch (error) {
      setProblem(explain(error).text);
    }
  }

  return {
    links,
    closed: registering.who === "nobody",
    full: refused || links.length >= maxLinks,
    uses,
    onUses: setUses,
    making,
    onMake: () => void make(),
    made: made && { url: made.url, maxUses: made.link.max_uses, onCopy: () => void copy(made.url) },
    problem,
    onEnd: (id: RegistrationLinkId) => void end(id),
  };
}

type Asked = { step: Step; about: ManagedAccount; password: string; busy: boolean; problem: string | null };

function useAccounts(props: Props) {
  const { login, everything, onChange, refresh } = props;
  const { mail } = everything.registering;
  const say = useSay();
  const explain = explainer(props);
  const [menu, setMenu] = useState<AccountId | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [asked, setAsked] = useState<Asked | null>(null);

  async function update({ id, is_admin }: ManagedAccount, change: Parameters<typeof updateAccount>[1]) {
    const changed = await updateAccount(id, change);
    onChange(({ accounts }) => ({ accounts: accounts.map((one) => (one.id === id ? changed : one)) }));
    // The links that they have made for others to register have ended too.
    if (is_admin && (changed.disabled || !changed.is_admin)) refresh();
    return changed;
  }

  async function confirm({ step, about, password }: Asked) {
    setAsked((open) => open && { ...open, busy: true, problem: null });
    try {
      if (step === "stop") await update(about, { disabled: true });
      else if (step === "remove-admin") await update(about, { is_admin: false });
      else await update(about, { is_admin: true, current_password: password });
      setAsked(null);
    } catch (error) {
      const { code, text } = explain(error);
      const problem = code === "login_failed" ? passwordText.wrongCurrent : text;
      setAsked((open) => open && { ...open, busy: false, problem });
    }
  }

  async function resume(account: ManagedAccount) {
    setProblem(null);
    try {
      const { email_proven } = await update(account, { disabled: false });
      say(mail && email_proven ? accountsText.resumed : accountsText.resumedNeedsLink);
    } catch (error) {
      setProblem(explain(error).text);
    }
  }

  const question: AccountsQuestion | null = asked && {
    ...asked,
    password: {
      email: login.account.email,
      value: asked.password,
      onChange: (password: string) => setAsked((open) => open && { ...open, password }),
    },
    onConfirm: () => void confirm(asked),
    onCancel: () => setAsked(null),
  };
  return {
    problem,
    menu,
    onMenu: setMenu,
    onStep: (step: Step, about: ManagedAccount) => {
      setProblem(null);
      setAsked({ step, about, password: "", busy: false, problem: null });
    },
    onResume: (account: ManagedAccount) => void resume(account),
    question,
  };
}
