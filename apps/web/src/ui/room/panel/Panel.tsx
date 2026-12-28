import { useLayoutEffect, useRef, type RefObject } from "react";
import { useLostFocus } from "../../hooks";
import { AiCard } from "../../ai/AiCard";
import { AnswerView } from "../../ai/AnswerView";
import { Ask } from "../../ai/Ask";
import { Notes } from "../../ai/Notes";
import { Transcript } from "../../ai/Transcript";
import { IconButton } from "../../parts/Button";
import { Icon, type IconName } from "../../parts/Icon";
import type { PanelName } from "../look";
import type { RoomViewProps } from "../room";
import { AccessSetting } from "./AccessSetting";
import { GuestLinkButton } from "./GuestLinkButton";
import { People, peopleTitle } from "./People";
import { Requests } from "./Requests";

type Props = {
  ref: RefObject<HTMLElement | null>;
  room: RoomViewProps;
  panel: PanelName;
  /** Gets the focus when the panel closes with the focus in it. */
  opener: RefObject<HTMLElement | null>;
};

/** The side panel: at its head either tabs or a title, and below them what was chosen. */
export function Panel({ ref, room, panel, opener }: Props) {
  const { others, look, ai, access, guestLink, requests, settings, records, reading } = room;
  const scroller = useRef<HTMLDivElement>(null);
  // An answer stands above the lines.
  const follows = panel === "log" && !ai?.answer;
  // What has just been said is at the end, and everything else starts at the top.
  useLayoutEffect(() => {
    const { current } = scroller;
    if (current) current.scrollTop = follows ? current.scrollHeight : 0;
  }, [panel, reading, ai?.answer?.text, follows && ai?.transcript]);
  useLostFocus(ref, () => opener.current?.focus());
  const isWritten = panel === "notes" || panel === "log";
  return (
    <aside ref={ref} className="panel" aria-label="サイドパネル">
      <Head room={room} panel={panel} />
      {ai?.participant && look.layout === "grid" && others.length > 0 && (
        <AiCard participant={ai.participant} actions={ai.actions} />
      )}
      <div ref={scroller} className="scroller" tabIndex={0}>
        {isWritten && ai?.answer && <AnswerView {...ai.answer} />}
        {panel === "notes" && ai?.notes && <Notes notes={ai.notes} onToggle={ai.actions.toggleTask} />}
        {panel === "log" && ai?.transcript && <Transcript lines={ai.transcript} />}
        {panel === "people" && requests && <Requests {...requests} />}
        {panel === "people" && <People room={room} />}
        {panel === "records" && records}
      </div>
      {isWritten && ai && <Ask onSend={ai.actions.question} />}
      {panel === "people" && guestLink && <GuestLinkButton {...guestLink} onSettings={settings?.onOpen} />}
      {panel === "records" && !reading && access && <AccessSetting {...access} />}
    </aside>
  );
}

type Tab = { name: PanelName; title: string; icon?: IconName };

/** What the AI writes has tabs, and the rest a title. Without the AI the rest has the tabs. */
function Head({ room, panel }: Pick<Props, "room" | "panel">) {
  const { ai, records, actions } = room;
  const written: Tab[] = [];
  if (ai?.notes) written.push({ name: "notes", title: "AI ノート", icon: "sparkle" });
  if (ai?.transcript) written.push({ name: "log", title: "発言録" });
  const rest: Tab[] = [{ name: "people", title: peopleTitle(room), icon: "users" }];
  if (records) rest.push({ name: "records", title: "録画一覧", icon: "folder" });

  const isWritten = panel === "notes" || panel === "log";
  const tabs = isWritten ? written : written.length === 0 && rest.length > 1 ? rest.map(withoutIcon) : [];
  const close = <IconButton icon="close" label="パネルを閉じる" onClick={() => actions.setPanel(null)} />;

  if (tabs.length > 0) {
    return (
      <div className="tabs">
        {tabs.map(({ name, title, icon }) => (
          <button key={name} type="button" aria-pressed={name === panel} onClick={() => actions.setPanel(name)}>
            {icon && <Icon name={icon} />}
            {title}
          </button>
        ))}
        {close}
      </div>
    );
  }
  const shown = rest.find(({ name }) => name === panel);
  return (
    <div className="spread heading">
      <h2>
        {shown?.icon && <Icon name={shown.icon} />}
        {shown?.title}
      </h2>
      {close}
    </div>
  );
}

const withoutIcon = ({ name, title }: Tab): Tab => ({ name, title });
