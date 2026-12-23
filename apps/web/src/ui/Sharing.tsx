// What the host and co-hosts can pass on during the call: the way in, and the recordings.
import { useEffect, useRef, useState } from "react";
import { createGuestInvite, setRecordingAccess, toApiFailure } from "../api";
import type { RecordingAccess, Role, RoomId, SessionToken } from "../generated/protocol";
import { accessName, apiMessage } from "../logic/messages";
import { AccessChoice } from "./AccessChoice";

type Props = { role: Role; roomId: RoomId; session: SessionToken; access: RecordingAccess };

export function Sharing({ role, roomId, session, access }: Props) {
  if (role === "guest") return null;
  return (
    <section aria-label="招待と公開範囲" className="sharing">
      <GuestLink roomId={roomId} session={session} />
      {role === "host" ? (
        <HostAccess roomId={roomId} session={session} access={access} />
      ) : (
        <p>
          録画を見たり保存したりできる人: <strong>{accessName[access]}</strong>
          <br />
          <span className="hint">変更できるのはホストだけです。</span>
        </p>
      )}
    </section>
  );
}

type Copy = { kind: "none" } | { kind: "copied" } | { kind: "by_hand"; url: string } | { kind: "failed"; message: string };

function GuestLink({ roomId, session }: { roomId: RoomId; session: SessionToken }) {
  // Kept, so that pressing again does not make yet another link. Safari also lets a page write to the
  // clipboard only right after a press, which the second one then is.
  const link = useRef<string>(null);
  const [copy, setCopy] = useState<Copy>({ kind: "none" });

  async function press() {
    try {
      const url = (link.current ??= (await createGuestInvite(roomId, session)).url);
      try {
        await navigator.clipboard.writeText(url);
        setCopy({ kind: "copied" });
      } catch {
        setCopy({ kind: "by_hand", url });
      }
    } catch (e) {
      setCopy({ kind: "failed", message: apiMessage(toApiFailure(e)) });
    }
  }

  return (
    <>
      <button type="button" onClick={() => void press()}>
        ゲストの招待リンクをコピー
      </button>
      <p role="status" className="hint">
        {copy.kind === "copied" && "コピーしました"}
        {copy.kind === "by_hand" && "コピーできませんでした。下のリンクを手動でコピーしてください。"}
      </p>
      {copy.kind === "by_hand" && (
        <label className="field">
          ゲストの招待リンク
          <input readOnly autoFocus value={copy.url} onFocus={(e) => e.target.select()} />
        </label>
      )}
      <p role="alert" className="error">
        {copy.kind === "failed" && copy.message}
      </p>
    </>
  );
}

function HostAccess({ roomId, session, access }: Omit<Props, "role">) {
  // Shown as chosen until the room says so too.
  const [chosen, setChosen] = useState<RecordingAccess | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => setChosen(null), [access]);

  async function choose(next: RecordingAccess) {
    setChosen(next);
    setError(null);
    try {
      await setRecordingAccess(roomId, session, next);
    } catch (e) {
      setChosen(null);
      setError(apiMessage(toApiFailure(e)));
    }
  }

  return (
    <>
      <AccessChoice value={chosen ?? access} onChange={(next) => void choose(next)} />
      <p role="alert" className="error">
        {error}
      </p>
    </>
  );
}
