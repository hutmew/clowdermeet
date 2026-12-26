import type { ReactNode } from "react";
import { endMessage, removedHint } from "../../logic/messages";
import type { EndReason } from "../../media";
import { useFocusOnMount } from "../hooks";
import { Button } from "../parts/Button";
import { HomeLink } from "../parts/HomeLink";
import { Icon } from "../parts/Icon";
import { Outside } from "../parts/Outside";
import { Sentences } from "../parts/Sentences";

type Props = {
  /** Of the meeting. */
  title: string;
  reason: EndReason;
  onRejoin: () => void;
  /** Absent for a guest who may not see the recordings, like `files`. */
  onOpenRecords?: () => void;
  files: ReactNode;
  /** For somebody who is logged in: the way to their dashboard. */
  home?: boolean;
};

/** Why the call is over for this person, and what can be done now. */
export function EndedView({ title, reason, onRejoin, onOpenRecords, files, home }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const again = (
    <Button icon="cam" className="btn primary" onClick={onRejoin}>
      もう一度参加する
    </Button>
  );
  return (
    <Outside>
      <main className="end">
        <div className="outro">
          <div className="symbol">
            <Icon name={reason === "left" ? "done" : "info"} />
          </div>
          <h1 ref={heading} tabIndex={-1}>
            {endMessage(reason)}
          </h1>
          <p className="quiet">
            {title}
            {reason === "lost" && (
              <>
                <br />
                再接続できませんでした。通信環境を確認してください。
              </>
            )}
          </p>
          {reason === "removed" && <p className="quiet"><Sentences>{removedHint}</Sentences></p>}
          {home ? (
            <div className="flex choices">
              {again}
              <HomeLink className="btn" />
            </div>
          ) : (
            again
          )}
          {onOpenRecords && (
            <Button icon="folder" className="btn sm" onClick={onOpenRecords}>
              録画一覧を開く
            </Button>
          )}
        </div>
        {files}
      </main>
    </Outside>
  );
}
