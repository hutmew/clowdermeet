import { useRef, type FormEvent } from "react";
import type { Meeting, RoomId } from "../../generated/protocol";
import { homeText, linkUnusable, roleName } from "../../logic/messages";
import { pages } from "../../logic/pages";
import { dateAndTime } from "../../logic/when";
import { useFocusOnMount } from "../hooks";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { Button, IconButton, PassingButton } from "../parts/Button";
import { Field } from "../parts/Field";
import { Icon } from "../parts/Icon";
import { LinkField } from "../parts/LinkField";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";

export type Meetings =
  | { kind: "loading" }
  /** Nothing to show yet. */
  | { kind: "failed"; onReload: () => void }
  | {
      kind: "list";
      /** In the order of the server, the one used last first. */
      meetings: Meeting[];
      /** The last request for them failed, so they are those from before. */
      stale: boolean;
      /** Absent when there are no more, or as many as a page may ask for. */
      onShowMore?: () => void;
    };

type Props = {
  account: AccountMenu;
  /** What stands in the field for joining by link. */
  link: string;
  onLink: (link: string) => void;
  /** They pressed 参加する, and it cannot be an invite. */
  linkUnusable: boolean;
  onOpenLink: () => void;
  meetings: Meetings;
  onCopy: (meeting: Meeting) => void;
  /** The meeting whose link the browser did not copy. It then stands below it, to copy it by hand. */
  byHand: RoomId | null;
};

/** The first page of somebody who is logged in. */
export function HomeView({ account, link, onLink, onOpenLink, meetings, onCopy, byHand, ...props }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const title = useRef<HTMLHeadingElement>(null);

  function submit(event: FormEvent) {
    event.preventDefault();
    onOpenLink();
  }

  return (
    <Outside beside={<AccountButton {...account} />}>
      <main className="archive home">
        <div className="spread heading">
          <h1 ref={heading} tabIndex={-1}>
            ホーム
          </h1>
          <a href={pages.create} className="btn primary">
            <Icon name="plus" />
            新しいミーティング
          </a>
        </div>
        <div className="extra">
          <form className="flex join" onSubmit={submit}>
            <Field
              label="招待リンク"
              value={link}
              onChange={(e) => onLink(e.target.value)}
              maxLength={500}
              placeholder="https://meet.example/join/…"
              required
            />
            <Button type="submit">参加する</Button>
          </form>
          {props.linkUnusable && <Notice problem>{linkUnusable}</Notice>}
        </div>
        <section className="files" aria-labelledby="meetings">
          <h2 ref={title} tabIndex={-1} id="meetings">
            ミーティング
          </h2>
          <List meetings={meetings} onCopy={onCopy} byHand={byHand} onLostFocus={() => title.current?.focus()} />
        </section>
      </main>
    </Outside>
  );
}

type ListProps = Pick<Props, "meetings" | "onCopy" | "byHand"> & { onLostFocus: () => void };

function List({ meetings, onCopy, byHand, onLostFocus }: ListProps) {
  const rows = useRef<HTMLUListElement>(null);
  /** How many there were when somebody asked for more. */
  const before = useRef(0);
  if (meetings.kind === "loading") {
    return (
      <div className="empty" role="status">
        <Icon name="cam" />
        {homeText.loading}
      </div>
    );
  }
  if (meetings.kind === "failed") {
    return (
      <div className="empty" role="alert">
        <Icon name="info" />
        {homeText.failed}
        <PassingButton onClick={meetings.onReload} onLostFocus={onLostFocus}>
          再読み込み
        </PassingButton>
      </div>
    );
  }
  const { meetings: list, stale, onShowMore } = meetings;
  return (
    <>
      {stale && <Notice problem>{homeText.stale}</Notice>}
      {list.length === 0 ? (
        <div className="empty" role="status">
          <Icon name="cam" />
          <p>{homeText.none}</p>
        </div>
      ) : (
        <ul ref={rows}>
          {list.map((meeting) => (
            <Row key={meeting.room_id} meeting={meeting} byHand={byHand === meeting.room_id} onCopy={onCopy} />
          ))}
        </ul>
      )}
      {onShowMore && (
        <PassingButton
          className="btn wide"
          onClick={() => {
            before.current = list.length;
            onShowMore();
          }}
          onLostFocus={() => {
            // There are no more to ask for. The first of those that have just come is the next to look at.
            const next = rows.current?.children[before.current]?.querySelector("a");
            if (next) next.focus();
            else onLostFocus();
          }}
        >
          さらに表示
        </PassingButton>
      )}
    </>
  );
}

type RowProps = { meeting: Meeting; byHand: boolean; onCopy: Props["onCopy"] };

function Row({ meeting, byHand, onCopy }: RowProps) {
  const { room_id, title, url, role, host, last_used_at, people_inside, control } = meeting;
  const date = dateAndTime(last_used_at);
  const about = role === "host" ? `ホスト・${date}` : `ホスト：${host.display_name}・${roleName[role]}・${date}`;
  const waiting = control?.waiting ?? 0;
  const records = `${title}の録画一覧`;
  const settings = `${title}の設定`;
  return (
    <li>
      <div className="file meeting">
        <div className="type">
          <Icon name="cam" />
        </div>
        <div className="grow">
          <div className="row about">
            <span className="ellipsis title" title={title}>
              {title}
            </span>
            {people_inside > 0 && (
              <span className="tag">
                <i className="dot" />
                {homeText.inCall(people_inside)}
              </span>
            )}
            {waiting > 0 && <span className="tag">{homeText.requests(waiting)}</span>}
          </div>
          <small>{about}</small>
          {waiting > 0 && <small>{homeText.joinToAnswer}</small>}
        </div>
        <div className="row actions">
          <a className="btn sm" href={url} aria-label={`${title}に参加する`}>
            参加する
          </a>
          {(control || meeting.recording_access === "everyone") && (
            <a className="ico sm" href={pages.recordings(room_id)} aria-label={records} title={records}>
              <Icon name="folder" />
            </a>
          )}
          {control && (
            <>
              <IconButton
                icon="copy"
                label={`${title}の招待リンクをコピー`}
                className="ico sm"
                onClick={() => onCopy(meeting)}
              />
              <a className="ico sm" href={pages.meeting(room_id)} aria-label={settings} title={settings}>
                <Icon name="settings" />
              </a>
            </>
          )}
        </div>
      </div>
      {byHand && <LinkField label={`${title}の招待リンク`} url={url} onCopy={() => onCopy(meeting)} autoFocus />}
    </li>
  );
}
