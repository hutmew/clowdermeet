import { useRef, useState } from "react";
import {
  setOwnSpeech,
  setOwnSummary,
  setSpeech,
  setSummary,
  tryOwnSpeech,
  tryOwnSummary,
  trySpeech,
  trySummary,
  type ServiceKind,
} from "../../api";
import type { ServiceSettings } from "../../generated/protocol";
import { apiMessage, passwordText, servicesText, tooOftenNoMail } from "../../logic/messages";
import { waitOf } from "../../logic/proof";
import {
  draftOf,
  draftProblem,
  isHalfSet,
  keptKey,
  newSpeech,
  newSummary,
  settingOf,
  triedText,
  type ServiceDraft,
  type ServiceProblem,
  type Tried,
} from "../../logic/services";
import type { Login } from "../login/LoginGate";
import { Dialog } from "../parts/Dialog";
import { Question } from "../parts/Question";
import { useSay } from "../parts/Toast";
import { ServiceForm } from "./ServiceForm";
import { ServicesCard, type ServicePartProps } from "./ServicesCard";

type Props = {
  login: Login;
  /** For the whole server, and not for the own meetings. */
  shared: boolean;
  settings: ServiceSettings;
  onChange: (settings: ServiceSettings) => void;
  /** Asks for the settings again, which are others by now. */
  refresh: () => void;
};

const ownTests = { speech: tryOwnSpeech, summary: tryOwnSummary };
const sharedTests = { speech: trySpeech, summary: trySummary };

/** What is open over the page. */
type Open = {
  /** An answer that comes late says nothing about the next one. */
  id: number;
  kind: ServiceKind;
  /** Null for the question whether the setting is removed. */
  draft: ServiceDraft | null;
  password: string;
  busy: boolean;
  problem: ServiceProblem | null;
};

/** The two services with what there is to do about them, and the dialog for that. */
export function Services({ login, shared, settings, onChange, refresh }: Props) {
  const say = useSay();
  const [open, setOpen] = useState<Open | null>(null);
  const opened = useRef(0);
  /** Which try is the last one of each. The answer to one from before a change says nothing about the new key. */
  const tries = useRef({ speech: 0, summary: 0 });
  const [testing, setTesting] = useState({ speech: false, summary: false });
  const heading = useRef<HTMLHeadingElement>(null);
  const changes = { speech: useRef<HTMLButtonElement>(null), summary: useRef<HTMLButtonElement>(null) };
  const [said, setSaid] = useState<Partial<Record<ServiceKind, Tried | null>>>({});
  const tell = (kind: ServiceKind, what: Tried | null) => setSaid((all) => ({ ...all, [kind]: what }));

  const toPart = (kind: ServiceKind) => (changes[kind].current ?? heading.current)?.focus();

  /** Another setting, or none. */
  function send(kind: ServiceKind, draft: ServiceDraft | null, current_password: string) {
    const proof = { current_password, mark: null };
    if (kind === "speech") {
      const change = shared ? setSpeech : setOwnSpeech;
      return change({ setting: draft && newSpeech(draft, shared), ...proof });
    }
    const change = shared ? setSummary : setOwnSummary;
    return change({ setting: draft && newSummary(draft, shared), ...proof });
  }

  async function confirm({ id, kind, draft, password }: Open) {
    const change = (more: Partial<Open>) => setOpen((open) => (open?.id === id ? { ...open, ...more } : open));
    const problem = draft && draftProblem(draft, shared);
    if (problem) return change({ problem });
    change({ busy: true, problem: null });
    try {
      onChange(await send(kind, draft, password));
      tries.current[kind]++;
      setTesting((all) => ({ ...all, [kind]: false }));
      tell(kind, null);
      setOpen((open) => (open?.id === id ? null : open));
      say(draft ? servicesText.saved : servicesText.removed);
    } catch (error) {
      change({ busy: false, problem: explain(error) });
    }
  }

  function explain(error: unknown): ServiceProblem {
    const failure = login.toFailure(error);
    const text = apiMessage(failure);
    switch (failure.kind === "api" && failure.code) {
      case "login_failed":
        return { at: "password", text: passwordText.wrongCurrent };
      case "key_of_another":
        return { at: "key", text };
      case "conflict":
        refresh();
        return { text: servicesText.tooLate };
      case "forbidden":
        refresh();
        return { text };
      case "invalid_request":
        // The rest was looked at here. So the key that was to stay does not open, or is not there any more.
        refresh();
        return { at: "key", text };
      default:
        return { text };
    }
  }

  async function test(kind: ServiceKind) {
    const { saved } = settingOf(settings, kind);
    if (!saved) return;
    const id = ++tries.current[kind];
    const isOver = () => tries.current[kind] !== id;
    setTesting((all) => ({ ...all, [kind]: true }));
    tell(kind, null);
    try {
      const { result } = await (shared ? sharedTests : ownTests)[kind]();
      if (isOver()) return;
      tell(kind, triedText(result, kind, saved.service));
    } catch (error) {
      const failure = login.toFailure(error);
      if (isOver()) return;
      const code = failure.kind === "api" && failure.code;
      // Somebody has removed it meanwhile, or nobody may see this page any more.
      if (code === "not_found" || code === "forbidden") refresh();
      else {
        const isTooOften = failure.kind === "api" && code === "too_often";
        const text = isTooOften ? tooOftenNoMail[waitOf(failure.waitSeconds)] : apiMessage(failure);
        tell(kind, { text, problem: true });
      }
    }
    setTesting((all) => ({ ...all, [kind]: false }));
  }

  const partOf = (kind: ServiceKind): ServicePartProps => {
    const begin = (draft: ServiceDraft | null) => {
      tell(kind, null);
      setOpen({ id: ++opened.current, kind, draft, password: "", busy: false, problem: null });
    };
    return {
      ...settingOf(settings, kind),
      testing: testing[kind],
      said: said[kind] ?? null,
      onChange: () => begin(draftOf(settings, kind)),
      onRemove: () => begin(null),
      onTest: () => void test(kind),
      change: changes[kind],
      onLostFocus: () => toPart(kind),
    };
  };

  return (
    <>
      <ServicesCard
        shared={shared}
        isHalf={isHalfSet(settings)}
        heading={heading}
        speech={partOf("speech")}
        summary={partOf("summary")}
      />
      {open && (
        <ServiceDialog
          {...open}
          shared={shared}
          settings={settings}
          ownEmail={login.account.email}
          onChange={(more) => setOpen((open) => open && { ...open, ...more })}
          onConfirm={() => void confirm(open)}
          onClose={() => setOpen(null)}
          onLostFocus={() => toPart(open.kind)}
        />
      )}
    </>
  );
}

type DialogProps = Omit<Open, "id"> & {
  shared: boolean;
  settings: ServiceSettings;
  ownEmail: string;
  onChange: (more: Partial<Pick<Open, "draft" | "password">>) => void;
  onConfirm: () => void;
  onClose: () => void;
  onLostFocus?: () => void;
};

/** For another setting, or whether there is to be none. */
export function ServiceDialog({ kind, draft, password, busy, problem, shared, settings, ...props }: DialogProps) {
  const { ownEmail, onChange, onConfirm, onClose, onLostFocus } = props;
  const onPassword = (password: string) => onChange({ password });
  if (draft) {
    return (
      <Dialog title={servicesText[kind]} onClose={onClose} onLostFocus={onLostFocus}>
        <ServiceForm
          kind={kind}
          shared={shared}
          draft={draft}
          onDraft={(draft) => onChange({ draft })}
          kept={keptKey(settings, kind, draft)}
          ownEmail={ownEmail}
          password={password}
          onPassword={onPassword}
          busy={busy}
          problem={problem}
          onSave={onConfirm}
        />
      </Dialog>
    );
  }
  const { fixed, saved } = settingOf(settings, kind);
  return (
    <Question
      title={servicesText.removeTitle}
      confirm={servicesText.removeConfirm}
      password={{ email: ownEmail, value: password, onChange: onPassword }}
      busy={busy}
      problem={problem?.text}
      onConfirm={onConfirm}
      onCancel={onClose}
      onLostFocus={onLostFocus}
    >
      {/* Another one may be faster with removing it. */}
      <p>{servicesText.removeQuestion(saved?.service ?? servicesText[kind])}</p>
      {!fixed && <p>{shared ? servicesText.thenOwn : servicesText.thenNone}</p>}
    </Question>
  );
}
