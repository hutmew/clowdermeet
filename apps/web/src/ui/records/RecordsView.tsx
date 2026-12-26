import type { ReactNode } from "react";
import { useFocusOnMount } from "../hooks";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { Button } from "../parts/Button";
import { HomeLink } from "../parts/HomeLink";
import { Outside } from "../parts/Outside";

type Props = {
  /** Of the meeting. */
  title: string;
  files: ReactNode;
  /** Back to the page after a call. Absent where somebody has come from the dashboard. */
  onBack?: () => void;
  /** Absent after a call, where nobody needs a login. */
  account?: AccountMenu;
};

/** The recordings of a meeting on a page of their own. */
export function RecordsView({ title, files, onBack, account }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <Outside beside={account && <AccountButton {...account} />}>
      <main className="archive">
        <div className="spread heading">
          <div>
            <small className="ellipsis">{title}</small>
            <h1 ref={heading} tabIndex={-1}>
              録画一覧
            </h1>
          </div>
          {onBack ? (
            <Button icon="left" className="btn sm" onClick={onBack}>
              退出画面に戻る
            </Button>
          ) : (
            <HomeLink />
          )}
        </div>
        {files}
      </main>
    </Outside>
  );
}
