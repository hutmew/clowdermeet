import type { RefObject } from "react";
import { useFocusOnMount } from "../../hooks";
import { Brand } from "../../parts/Brand";
import { IconButton } from "../../parts/Button";
import { Clock } from "../Clock";
import type { RoomViewProps } from "../room";
import { RecordingChip } from "./RecordingChip";
import { Signal } from "./Signal";
import { ViewChoice } from "./ViewChoice";

type Props = { room: RoomViewProps; moreButton: RefObject<HTMLButtonElement | null> };

/** The bar on top. */
export function Roof({ room, moreButton }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const { title, joinedAt, signal, look, actions } = room;
  return (
    <header className="roof">
      <Brand newTab />
      <i className="rule" />
      <div className="info flex">
        <h1 ref={heading} tabIndex={-1} className="ellipsis">
          {title}
        </h1>
        <div className="duration flex">
          <Signal bars={signal} />
          <Clock since={joinedAt} label="通話時間" />
        </div>
      </div>
      <RecordingChip room={room} />
      <i className="rule" />
      <div className="tools flex">
        <ViewChoice look={look} actions={actions} moreButton={moreButton} />
        <IconButton icon="settings" label="機器の設定" onClick={() => actions.setSettings(true)} />
        {actions.toggleFullscreen && (
          <IconButton
            icon="full"
            label="全画面を切り替える"
            className="ico fullscreen"
            onClick={actions.toggleFullscreen}
          />
        )}
      </div>
    </header>
  );
}
