import { useRef } from "react";
import type { Role } from "../../generated/protocol";
import { roleName } from "../../logic/messages";
import { Button } from "../parts/Button";
import { Icon } from "../parts/Icon";
import { Landing } from "../parts/Landing";
import { Outside } from "../parts/Outside";

/** `name` is absent for the link that all guests share. */
export type InviteLink = { role: Role; name?: string; url: string };

type Props = {
  title: string;
  hostUrl: string;
  links: InviteLink[];
  onCopy: (url: string) => void;
  onReset: () => void;
};

export function InvitesView({ title, hostUrl, links, onCopy, onReset }: Props) {
  return (
    <Outside>
      <Landing
        icon="link"
        eyebrow="招待リンク"
        title={title}
        text="参加する人の役割に合ったリンクを送ってください。"
        note="このタブを閉じるとリンクを再表示できません。先にコピーしてください。"
      >
        <div className="fields">
          {links.map((link) => (
            <Invite key={link.url} {...link} onCopy={onCopy} />
          ))}
          <a
            className="btn primary wide"
            href={hostUrl}
            target="_blank"
            rel="noreferrer"
            aria-label="ホストとして参加（新しいタブ）"
          >
            <Icon name="right" />
            ホストとして参加
          </a>
          <Button className="reset" onClick={onReset}>
            別のミーティングを作成
          </Button>
        </div>
      </Landing>
    </Outside>
  );
}

function Invite({ role, name, url, onCopy }: InviteLink & Pick<Props, "onCopy">) {
  const input = useRef<HTMLInputElement>(null);
  const label = `${roleName[role]}${name ? ` ${name}` : ""}のリンク`;
  return (
    <section className="invite">
      <div className="flex">
        <span className="tag">{roleName[role]}</span>
        <b className="n ellipsis">{name ?? "全員共通"}</b>
      </div>
      <div className="field">
        <input ref={input} readOnly aria-label={label} value={url} onFocus={(e) => e.target.select()} />
        <Button
          icon="copy"
          className="btn sm copy"
          aria-label={`${label}をコピー`}
          onClick={() => {
            // Shows what is copied, and is ready for doing it by hand.
            input.current?.focus();
            input.current?.select();
            onCopy(url);
          }}
        >
          コピー
        </Button>
      </div>
    </section>
  );
}
