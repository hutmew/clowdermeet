import { useRef } from "react";
import type { RegistrationLinkEntry, RegistrationLinkId } from "../../generated/protocol";
import { linksText, registerText } from "../../logic/messages";
import { dateAndTime } from "../../logic/when";
import { useLostRow } from "../hooks";
import { Button, PassingButton } from "../parts/Button";
import { Icon } from "../parts/Icon";
import { LinkField } from "../parts/LinkField";
import { Notice } from "../parts/Notice";
import { Segments } from "../parts/Segments";

/** For how many people one can be. The server takes no others. */
const uses = [1, 10, 100] as const;
export type Uses = (typeof uses)[number];

type Props = {
  /** Those that work, the newest first. */
  links: RegistrationLinkEntry[];
  /** Nobody may register, so none of them works now. */
  closed: boolean;
  /** There are as many as there can be. */
  full: boolean;
  uses: Uses;
  onUses: (uses: Uses) => void;
  making: boolean;
  onMake: () => void;
  /** The one that was just made. Nobody can ask for it again. */
  made: { url: string; maxUses: number; onCopy: () => void } | null;
  problem: string | null;
  onEnd: (id: RegistrationLinkId) => void;
};

/** The links with which people register. */
export function LinksCard({ links, closed, full, making, onMake, made, problem, onEnd, ...props }: Props) {
  const title = useRef<HTMLHeadingElement>(null);
  const goOn = () => title.current?.focus();
  return (
    <section className="files" aria-labelledby="links">
      <h2 ref={title} tabIndex={-1} id="links">
        {registerText.link}
      </h2>
      <div className="parts">
        {closed && <p className="helper">{linksText.closed}</p>}
        {!closed && full && (
          <p className="helper" role="status">
            {linksText.full}
          </p>
        )}
        {!closed && !full && (
          <>
            <Segments
              label={linksText.uses}
              choices={uses.map((value) => ({ value, label: linksText.people(value) }))}
              value={props.uses}
              onChange={props.onUses}
            />
            <PassingButton
              className="btn fit"
              aria-disabled={making || undefined}
              onClick={() => !making && onMake()}
              onLostFocus={goOn}
            >
              {making ? linksText.making : linksText.make}
            </PassingButton>
          </>
        )}
        {!closed && made && (
          <div className="extra">
            {/* Another link is a new field, which takes the focus again. */}
            <LinkField key={made.url} label={registerText.link} url={made.url} onCopy={made.onCopy} autoFocus />
            <p className="helper">{made.maxUses === 1 ? linksText.newForOne : linksText.newForMore(made.maxUses)}</p>
          </div>
        )}
        {problem && <Notice problem>{problem}</Notice>}
        {links.length === 0 && <p className="helper">{linksText.none}</p>}
      </div>
      {links.length > 0 && (
        <ul>
          {links.map((link) => (
            <Row key={link.id} link={link} onEnd={onEnd} onLostFocus={goOn} />
          ))}
        </ul>
      )}
    </section>
  );
}

type RowProps = { link: RegistrationLinkEntry; onEnd: Props["onEnd"]; onLostFocus: () => void };

function Row({ link, onEnd, onLostFocus }: RowProps) {
  const { id, ending, uses, max_uses, expires_at, created_at, made_by } = link;
  const row = useRef<HTMLLIElement>(null);
  useLostRow(row, onLostFocus);
  return (
    <li ref={row} className="file">
      <div className="type">
        <Icon name="link" />
      </div>
      <div className="grow">
        <div className="ellipsis title">{linksText.one(ending)}</div>
        <small>{linksText.used(uses, max_uses, dateAndTime(expires_at))}</small>
        <small>{linksText.made(dateAndTime(created_at), made_by.display_name)}</small>
      </div>
      <div className="row actions">
        <Button className="btn sm" aria-label={linksText.endThis(ending)} onClick={() => onEnd(id)}>
          {linksText.end}
        </Button>
      </div>
    </li>
  );
}
