import { useId, useRef, useState, type FormEvent } from "react";
import { createRoom, toApiFailure } from "../api";
import type { CreateRoomResponse, RecordingAccess } from "../generated/protocol";
import { apiMessage, roleName } from "../logic/messages";
import { AccessChoice } from "./AccessChoice";
import { useFocusOnMount } from "./hooks";
import { SourceLink } from "./SourceLink";

// Kept for this tab only, so that a reload does not lose the host link.
const storageKey = "clowdermeet:created-room";

// MAX_CO_HOSTS in crates/server/src/api.rs.
const maxCoHosts = 10;

type Created = { title: string; response: CreateRoomResponse };

function restore(): Created | null {
  try {
    return JSON.parse(sessionStorage.getItem(storageKey) ?? "null") as Created | null;
  } catch {
    return null;
  }
}

export function CreateRoomPage() {
  const [created, setCreated] = useState(restore);

  if (created) {
    return (
      <Invites
        created={created}
        onReset={() => {
          sessionStorage.removeItem(storageKey);
          setCreated(null);
        }}
      />
    );
  }
  return (
    <CreateForm
      onCreated={(next) => {
        sessionStorage.setItem(storageKey, JSON.stringify(next));
        setCreated(next);
      }}
    />
  );
}

function CreateForm({ onCreated }: { onCreated: (created: Created) => void }) {
  const [title, setTitle] = useState("");
  const [hostName, setHostName] = useState("");
  const [coHosts, setCoHosts] = useState<{ key: number; name: string }[]>([]);
  const nextKey = useRef(0);
  const [access, setAccess] = useState<RecordingAccess>("hosts");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const full = coHosts.length >= maxCoHosts;

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    if (!title.trim() || !hostName.trim()) {
      setError("ミーティング名とホストの名前を入力してください。");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const response = await createRoom({
        title: title.trim(),
        host_name: hostName.trim(),
        co_host_names: coHosts.map((c) => c.name.trim()).filter(Boolean),
        recording_access: access,
      });
      onCreated({ title: title.trim(), response });
    } catch (e) {
      setError(apiMessage(toApiFailure(e)));
      setBusy(false);
    }
  }

  return (
    <main className="page">
      <h1 ref={heading} tabIndex={-1}>
        ミーティングを作成
      </h1>
      <form className="stack" onSubmit={submit}>
        <label className="field">
          ミーティング名
          <input value={title} onChange={(e) => setTitle(e.target.value)} required maxLength={120} />
        </label>
        <label className="field">
          ホストの名前
          <input value={hostName} onChange={(e) => setHostName(e.target.value)} required maxLength={60} />
        </label>
        <fieldset>
          <legend>共同ホスト（任意）</legend>
          <p className="hint">共同ホストも録画の開始と停止ができます。一人ずつ専用のリンクを発行します。</p>
          {coHosts.map((coHost, index) => (
            <div className="row" key={coHost.key}>
              <label className="field grow">
                共同ホスト{index + 1}の名前
                <input
                  autoFocus
                  value={coHost.name}
                  maxLength={60}
                  onChange={(e) =>
                    setCoHosts(coHosts.map((c) => (c.key === coHost.key ? { ...c, name: e.target.value } : c)))
                  }
                />
              </label>
              <button
                type="button"
                aria-label={`共同ホスト${index + 1}を削除`}
                onClick={() => setCoHosts(coHosts.filter((c) => c.key !== coHost.key))}
              >
                削除
              </button>
            </div>
          ))}
          <button
            type="button"
            aria-disabled={full}
            onClick={() => !full && setCoHosts([...coHosts, { key: nextKey.current++, name: "" }])}
          >
            共同ホストを追加
          </button>
          <p role="status" className="hint">
            {full && `共同ホストは${maxCoHosts}人までです。`}
          </p>
        </fieldset>
        <AccessChoice value={access} onChange={setAccess} />
        <p role="alert" className="error">
          {error}
        </p>
        <button type="submit" className="primary" aria-disabled={busy}>
          {busy ? "作成しています" : "作成してリンクを発行"}
        </button>
      </form>
      <SourceLink />
    </main>
  );
}

function Invites({ created, onReset }: { created: Created; onReset: () => void }) {
  const { host, co_hosts, guest } = created.response.invites;
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <main className="page">
      <h1 ref={heading} tabIndex={-1}>
        「{created.title}」の招待リンク
      </h1>
      <p className="notice">
        リンクを知っている人は、その役割で参加できます。相手に合ったリンクだけを送ってください。このタブを閉じると、もう一度表示することはできません。
      </p>
      <ul className="invites">
        <InviteLink label={`${roleName.host}: ${host.name}`} url={host.url} />
        {co_hosts.map((c) => (
          <InviteLink key={c.url} label={`${roleName.co_host}: ${c.name}`} url={c.url} />
        ))}
        <InviteLink label={`${roleName.guest}（全員共通）`} url={guest.url} />
      </ul>
      <div className="row">
        <a className="button primary" href={host.url} target="_blank" rel="noreferrer">
          ホストとして参加する（新しいタブ）
        </a>
        <button type="button" onClick={onReset}>
          別のミーティングを作成
        </button>
      </div>
      <SourceLink />
    </main>
  );
}

function InviteLink({ label, url }: { label: string; url: string }) {
  const id = useId();
  const input = useRef<HTMLInputElement>(null);
  const [status, setStatus] = useState("");

  async function copy() {
    try {
      await navigator.clipboard.writeText(url);
      setStatus("コピーしました");
    } catch {
      input.current?.select();
      setStatus("コピーできませんでした。選択した文字列を手動でコピーしてください。");
    }
  }

  return (
    <li>
      <label htmlFor={id}>{label}</label>
      <div className="row">
        <input id={id} ref={input} className="grow" readOnly value={url} onFocus={(e) => e.target.select()} />
        <button type="button" aria-label={`${label}のリンクをコピー`} onClick={copy}>
          コピー
        </button>
      </div>
      <span role="status" className="hint">
        {status}
      </span>
    </li>
  );
}
