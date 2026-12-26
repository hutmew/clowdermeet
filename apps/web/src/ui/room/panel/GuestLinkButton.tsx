import { Button } from "../../parts/Button";
import { Field } from "../../parts/Field";
import type { GuestLink } from "../room";

/** Not in the design: the link of the meeting and its settings, for the host and co-hosts. */
export function GuestLinkButton({ onCopy, byHand, onSettings }: GuestLink & { onSettings?: () => void }) {
  return (
    <div className="foot" data-addition="guest-link">
      {byHand && <Field label="招待リンク" readOnly autoFocus value={byHand} onFocus={(e) => e.target.select()} />}
      <Button icon="copy" onClick={onCopy}>
        招待リンクをコピー
      </Button>
      {onSettings && (
        <Button icon="settings" onClick={onSettings}>
          ミーティングの設定
        </Button>
      )}
    </div>
  );
}
