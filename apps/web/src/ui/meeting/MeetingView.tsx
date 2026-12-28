import type { ComponentProps } from "react";
import type { Meeting, MeetingControl } from "../../generated/protocol";
import { meetingText } from "../../logic/messages";
import { pages } from "../../logic/pages";
import { useFocusOnMount } from "../hooks";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { HomeLink } from "../parts/HomeLink";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { MeetingSettings, NewLinkQuestion, type NewLink } from "./MeetingSettings";

type Props = Pick<ComponentProps<typeof MeetingSettings>, "texts" | "actions" | "problem"> & {
  account: AccountMenu;
  meeting: Meeting;
  /** `meeting.control`. Whoever does not get it sees `PageState kind="forbidden"` instead of this page. */
  control: MeetingControl;
  /** It has just been made, and nobody has the link yet. */
  created: boolean;
  /** Whether the question about a new link is open, and how far that is. */
  newLink: NewLink | null;
};

/** The page of a meeting, for its host and the co-hosts. */
export function MeetingView({ account, meeting, created, newLink, ...settings }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <Outside beside={<AccountButton {...account} />}>
      <main className="archive">
        <div className="spread heading">
          <div className="grow">
            <small>ミーティングの設定</small>
            <h1 ref={heading} tabIndex={-1}>
              {meeting.title}
            </h1>
          </div>
          <HomeLink />
        </div>
        {created && <Notice>{meetingText.created}</Notice>}
        <div className="flex">
          <a className="btn primary" href={meeting.url}>
            <Icon name="cam" />
            参加する
          </a>
          <a className="btn" href={pages.recordings(meeting.room_id)}>
            <Icon name="folder" />
            録画一覧
          </a>
        </div>
        <div className="fields">
          <MeetingSettings meeting={meeting} {...settings} />
        </div>
      </main>
      {newLink && <NewLinkQuestion {...newLink} />}
    </Outside>
  );
}
