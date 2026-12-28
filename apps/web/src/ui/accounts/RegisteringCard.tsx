import { useEffect, useId, useRef, type FormEvent } from "react";
import type { RegisteringSettings, WhoMayRegister } from "../../generated/protocol";
import { registeringText, whoMayRegister, whoMayRegisterHint } from "../../logic/messages";
import { useChange } from "../hooks";
import { Button } from "../parts/Button";
import { Field } from "../parts/Field";
import { Notice } from "../parts/Notice";
import { Segments } from "../parts/Segments";

type Props = {
  /** The one that is chosen. It may not be saved yet. */
  who: WhoMayRegister;
  onWho: (who: WhoMayRegister) => void;
  /** Whether this server sends mail. Without it nobody can prove an address, so two of the four do nothing. */
  mail: RegisteringSettings["mail"];
  /** What stands in the field, which is there for `domains` only. */
  domains: string;
  onDomains: (domains: string) => void;
  saving: boolean;
  /** The question whether everybody may is open. */
  asking?: boolean;
  /** Why the last change did not work, and whether it is about what stands in the field. */
  problem: { text: string; atField?: boolean } | null;
  onSave: () => void;
};

const inOrder = ["link", "domains", "anybody", "nobody"] as const satisfies WhoMayRegister[];
const needsMail = (who: WhoMayRegister) => who === "domains" || who === "anybody";

/** Who may register on this server. A choice is saved when it is pressed, the domains with a button. */
export function RegisteringCard(props: Props) {
  const { who, onWho, mail, domains, onDomains, saving, asking = false, problem, onSave } = props;
  const title = useId();
  const card = useRef<HTMLElement>(null);
  const field = useRef<HTMLInputElement>(null);
  // The dialog gives the focus back to the one that was pressed. Whoever has refused is at the one that counts again.
  useChange(asking, () => {
    if (!asking) card.current?.querySelector<HTMLInputElement>("input:checked")?.focus();
  });
  useEffect(() => {
    if (problem?.atField) field.current?.focus();
  }, [problem]);

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!saving) onSave();
  }

  return (
    <section ref={card} className="fields" aria-labelledby={title}>
      <h2 id={title}>{registeringText.title}</h2>
      <Segments
        labelledBy={title}
        choices={inOrder.map((value) => ({
          value,
          label: whoMayRegister[value],
          disabled: !mail && needsMail(value),
        }))}
        value={who}
        onChange={onWho}
        hint={!mail && needsMail(who) ? registeringText.withoutEffect(whoMayRegister[who]) : whoMayRegisterHint[who]}
      />
      {!mail && <p className="helper">{registeringText.noMail}</p>}
      {/* Without mail the server does not take any. */}
      {mail && who === "domains" && (
        <form className="extra" onSubmit={submit} noValidate>
          <Field
            ref={field}
            label="ドメイン"
            hint={registeringText.domainsHint}
            value={domains}
            onChange={(e) => onDomains(e.target.value)}
            maxLength={undefined}
            autoCapitalize="none"
            spellCheck={false}
            aria-invalid={problem?.atField}
          />
          <Button type="submit" className="btn fit" aria-disabled={saving || undefined}>
            保存する
          </Button>
        </form>
      )}
      {problem && <Notice problem>{problem.text}</Notice>}
    </section>
  );
}
