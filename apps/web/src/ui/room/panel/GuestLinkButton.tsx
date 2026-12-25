import { Button } from "../../parts/Button";
import { Field } from "../../parts/Field";
import type { GuestLink } from "../room";

/** Not in the design: one more link for guests, for the host and co-hosts. */
export function GuestLinkButton({ onCopy, byHand }: GuestLink) {
  return (
    <div className="foot" data-addition="guest-link">
      {byHand && (
        <Field label="ゲストの招待リンク" readOnly autoFocus value={byHand} onFocus={(e) => e.target.select()} />
      )}
      <Button icon="copy" onClick={onCopy}>
        ゲストの招待リンクをコピー
      </Button>
    </div>
  );
}
