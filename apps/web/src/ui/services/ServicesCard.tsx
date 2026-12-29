import { useId, type Ref } from "react";
import type { ServiceKind } from "../../api";
import { servicesText } from "../../logic/messages";
import type { KindSetting, Shown, Tried } from "../../logic/services";
import { Button, PassingButton } from "../parts/Button";
import { Notice } from "../parts/Notice";

export type ServicePartProps = KindSetting & {
  /** The key is being tried. */
  testing: boolean;
  /** What came of that, or why something did not work. */
  said: Tried | null;
  /** These two ask first. */
  onChange: () => void;
  onRemove: () => void;
  onTest: () => void;
  /** The place for the focus when a button or a dialog that had it is gone. It is not there if nothing can be changed. */
  change?: Ref<HTMLButtonElement>;
  onLostFocus?: () => void;
};

type Props = Record<ServiceKind, ServicePartProps> & {
  /** For the whole server, and not for the own meetings. */
  shared: boolean;
  /** Only one of the two is set, so nothing is made. */
  isHalf: boolean;
  heading?: Ref<HTMLHeadingElement>;
};

/** Which services make the texts of recordings: in the own settings, and on the page of the server. */
export function ServicesCard({ shared, isHalf, heading, speech, summary }: Props) {
  const title = useId();
  return (
    <section className="fields" aria-labelledby={title}>
      <h2 id={title} ref={heading} tabIndex={-1}>
        {servicesText.title}
      </h2>
      {/* What there is to know before something is set. */}
      {!(speech.fixed && summary.fixed) && (
        <div className="helper">
          <p>{shared ? servicesText.server : servicesText.own}</p>
          <p>{servicesText.keys}</p>
        </div>
      )}
      <Part name={servicesText.speech} shared={shared} {...speech} />
      <Part name={servicesText.summary} shared={shared} {...summary} />
      {/* On the page of the server everybody can set the other one for themselves, and it says so. */}
      {isHalf && !shared && <p className="helper">{servicesText.needsBoth}</p>}
    </section>
  );
}

function Part({ name, shared, ...part }: ServicePartProps & { name: string; shared: boolean }) {
  const { fixed, saved, testing, said, onChange, onRemove, onTest, change, onLostFocus } = part;
  const id = useId();
  const labelled = (label: string) => ({ "aria-label": servicesText.buttonOf(name, label), children: label });
  const set = saved ? servicesText.change : servicesText.set;
  return (
    <div className="extra" role="group" aria-labelledby={id}>
      <span className="heading-line" id={id}>
        {name}
      </span>
      {fixed && (
        <>
          <Service {...fixed} />
          <p className="helper">{shared ? servicesText.fixedInEnv : servicesText.fixed}</p>
          {saved && <p className="helper">{servicesText.unused(saved.service)}</p>}
        </>
      )}
      {!fixed && saved && <Service {...saved} />}
      {!fixed && !saved && <p className="helper">{servicesText.none}</p>}
      {!fixed && saved?.lost && <Notice problem>{servicesText.lost}</Notice>}
      {!fixed && saved?.modelOf && <Notice>{servicesText.otherModel(saved.modelOf)}</Notice>}
      {(!fixed || saved) && (
        <div className="flex">
          {!fixed && <Button ref={change} onClick={onChange} {...labelled(set)} />}
          {!fixed && saved && !saved.lost && (
            <PassingButton
              aria-disabled={testing || undefined}
              onLostFocus={() => onLostFocus?.()}
              onClick={() => !testing && onTest()}
              {...labelled(testing ? servicesText.testing : servicesText.test)}
            />
          )}
          {saved && <Button onClick={onRemove} {...labelled(servicesText.remove)} />}
        </div>
      )}
      {said && <Notice problem={said.problem}>{said.text}</Notice>}
    </div>
  );
}

function Service({ service, details }: Shown) {
  return (
    <div>
      <span>{service}</span>
      {details.length > 0 && <p className="helper address">{details.join("・")}</p>}
    </div>
  );
}
