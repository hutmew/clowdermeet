import type { ReactNode } from "react";
import { useFocusOnMount } from "../hooks";
import { Button } from "../parts/Button";
import { Outside } from "../parts/Outside";

type Props = {
  /** Of the meeting. */
  title: string;
  files: ReactNode;
  onBack: () => void;
};

/** The recordings of a meeting on a page of their own. */
export function RecordsView({ title, files, onBack }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <Outside>
      <main className="archive">
        <div className="spread heading">
          <div>
            <small className="ellipsis">{title}</small>
            <h1 ref={heading} tabIndex={-1}>
              録画一覧
            </h1>
          </div>
          <Button icon="left" className="btn sm" onClick={onBack}>
            退出画面に戻る
          </Button>
        </div>
        {files}
      </main>
    </Outside>
  );
}
