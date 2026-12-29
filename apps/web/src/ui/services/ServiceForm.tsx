import type { FormEvent } from "react";
import type { ServiceKind } from "../../api";
import { passwordText, servicesText } from "../../logic/messages";
import { speechNames, summaryNames, type ServiceDraft, type ServiceProblem } from "../../logic/services";
import { useFormFocus } from "../hooks";
import { SubmitButton } from "../parts/Button";
import { Field, refuseBlank } from "../parts/Field";
import { Notice } from "../parts/Notice";
import { PasswordField } from "../parts/PasswordField";
import { Segments } from "../parts/Segments";
import { KeyField } from "./KeyField";

type Props = {
  kind: ServiceKind;
  /** For the whole server, which has a limit of a day. */
  shared: boolean;
  draft: ServiceDraft;
  onDraft: (draft: ServiceDraft) => void;
  /** The end of the key that stays if none is typed, if there is one. */
  kept: string | null;
  ownEmail: string;
  password: string;
  onPassword: (password: string) => void;
  busy: boolean;
  problem: ServiceProblem | null;
  onSave: () => void;
};

const choicesOf = <T extends string>(names: Record<T, string>) =>
  (Object.entries(names) as [T, string][]).map(([value, label]) => ({ value, label }));

const choices: Record<ServiceKind, { value: ServiceDraft["service"]; label: string }[]> = {
  speech: choicesOf(speechNames),
  summary: choicesOf(summaryNames),
};

/** Another setting for one of the two services, in its dialog. */
export function ServiceForm({ kind, shared, draft, onDraft, kept, ownEmail, password, onPassword, ...state }: Props) {
  const { busy, problem, onSave } = state;
  const form = useFormFocus(problem);
  const change = (more: Partial<ServiceDraft>) => onDraft({ ...draft, ...more });
  const isWrong = (at: ServiceProblem["at"]) => problem?.at === at || undefined;

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onSave();
  }

  return (
    <form ref={form} className="parts" onSubmit={submit} noValidate>
      <Segments
        label={servicesText.service}
        choices={choices[kind]}
        value={draft.service}
        onChange={(service) => change({ service })}
      />
      {draft.service === "azure" && (
        <Field
          label={servicesText.resource}
          hint={servicesText.resourceHint}
          value={draft.resource}
          onChange={(e) => change({ resource: e.target.value })}
          autoCapitalize="none"
          spellCheck={false}
          aria-invalid={isWrong("resource")}
          required
        />
      )}
      <KeyField
        value={draft.key}
        onChange={(key) => change({ key })}
        hint={kept === null ? undefined : servicesText.keep(kept)}
        invalid={isWrong("key")}
        required={kept === null}
      />
      {kind === "summary" && (
        <Field
          label={servicesText.model}
          hint={servicesText.modelHint}
          value={draft.model}
          onChange={(e) => change({ model: e.target.value })}
          maxLength={100}
          autoCapitalize="none"
          spellCheck={false}
          aria-invalid={isWrong("model")}
        />
      )}
      {shared && (
        <Field
          label={kind === "speech" ? servicesText.hours : servicesText.tokens}
          hint={kind === "speech" ? servicesText.hoursHint : servicesText.tokensHint}
          value={draft.perDay}
          onChange={(e) => change({ perDay: e.target.value })}
          inputMode="numeric"
          aria-invalid={isWrong("perDay")}
        />
      )}
      {/* Tells a password manager whose password this is. */}
      <input type="text" autoComplete="username" value={ownEmail} readOnly hidden />
      <PasswordField
        label={passwordText.current}
        value={password}
        onChange={onPassword}
        autoComplete="current-password"
        invalid={isWrong("password")}
      />
      {problem && <Notice problem>{problem.text}</Notice>}
      <SubmitButton busy={busy && servicesText.save}>{servicesText.save}</SubmitButton>
    </form>
  );
}
