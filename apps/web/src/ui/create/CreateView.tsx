import type { FormEvent } from "react";
import type { RecordingAccess } from "../../generated/protocol";
import { AccessChoice } from "../parts/AccessChoice";
import { Button, IconButton, SubmitButton } from "../parts/Button";
import { Field, refuseBlank } from "../parts/Field";
import { Icon } from "../parts/Icon";
import { Landing } from "../parts/Landing";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";

// MAX_CO_HOSTS in crates/server/src/api.rs.
const maxCoHosts = 10;

export type RoomDraft = {
  title: string;
  hostName: string;
  coHosts: { key: number; name: string }[];
  access: RecordingAccess;
};

type Props = {
  draft: RoomDraft;
  onChange: (draft: RoomDraft) => void;
  creating: boolean;
  error: string | null;
  onCreate: () => void;
  /** An example, for the empty field. */
  hostExample?: string;
};

export function CreateView({ draft, onChange, creating, error, onCreate, hostExample = "例　参加者A" }: Props) {
  const { coHosts } = draft;
  const change = (part: Partial<RoomDraft>) => onChange({ ...draft, ...part });

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!creating && !refuseBlank(event.currentTarget)) onCreate();
  }

  return (
    <Outside
      beside={
        <a href="/?link" className="row sm">
          <Icon name="link" />
          リンクで参加
        </a>
      }
    >
      <Landing
        icon="cam"
        eyebrow="新しいミーティング"
        title="ミーティングを作成"
        text="会議名とホストの名前を入力すると、役割ごとの招待リンクを発行します。"
      >
        <form className="fields" onSubmit={submit}>
          <Field
            label="ミーティング名"
            value={draft.title}
            onChange={(e) => change({ title: e.target.value })}
            maxLength={120}
            placeholder="例　プロダクトデザイン定例"
            required
          />
          <Field
            label="ホストの名前"
            value={draft.hostName}
            onChange={(e) => change({ hostName: e.target.value })}
            placeholder={hostExample}
            required
          />
          <section className="extra">
            <div className="spread">
              <span className="heading-line">
                共同ホスト <small>任意</small>
              </span>
              <small>{`${coHosts.length} / ${maxCoHosts}`}</small>
            </div>
            {coHosts.map(({ key, name }, index) => (
              <div className="flex" key={key}>
                <input
                  className="input"
                  aria-label={`共同ホスト${index + 1}の名前`}
                  autoFocus
                  value={name}
                  onChange={(e) =>
                    change({ coHosts: coHosts.map((c) => (c.key === key ? { key, name: e.target.value } : c)) })
                  }
                  maxLength={60}
                  placeholder="共同ホストの名前"
                />
                <IconButton
                  icon="close"
                  label="共同ホストを削除"
                  aria-label={`共同ホスト${index + 1}を削除`}
                  onClick={() => change({ coHosts: coHosts.filter((c) => c.key !== key) })}
                />
              </div>
            ))}
            {coHosts.length < maxCoHosts ? (
              <Button
                icon="plus"
                className="btn add sm"
                onClick={() => change({ coHosts: [...coHosts, { key: (coHosts.at(-1)?.key ?? 0) + 1, name: "" }] })}
              >
                共同ホストを追加
              </Button>
            ) : (
              <small role="status">{`共同ホストは${maxCoHosts}人までです。`}</small>
            )}
            <p className="helper">共同ホストには専用リンクを発行します。録画の開始と停止ができます。</p>
          </section>
          <AccessChoice value={draft.access} onChange={(access) => change({ access })} />
          {error && <Notice problem>{error}</Notice>}
          <SubmitButton busy={creating && "作成しています…"}>作成してリンクを発行</SubmitButton>
        </form>
      </Landing>
    </Outside>
  );
}
