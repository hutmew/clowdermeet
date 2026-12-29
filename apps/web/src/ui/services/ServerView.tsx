import type { ReactNode } from "react";
import { useFocusOnMount } from "../hooks";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { HomeLink } from "../parts/HomeLink";
import { Outside } from "../parts/Outside";

type Props = {
  account: AccountMenu;
  /** Which ones make the texts of recordings: `Services`. */
  services: ReactNode;
};

/** What administrators set for everybody. */
export function ServerView({ account, services }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <Outside beside={<AccountButton {...account} />}>
      <main className="archive">
        <div className="spread heading">
          <h1 ref={heading} tabIndex={-1}>
            サーバーの設定
          </h1>
          <HomeLink />
        </div>
        {services}
      </main>
    </Outside>
  );
}
