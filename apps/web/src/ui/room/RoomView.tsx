import { useLayoutEffect, useRef } from "react";
import { AiCard } from "../ai/AiCard";
import { useMedia } from "../hooks";
import { DevicesDialog } from "./DevicesDialog";
import { Dock } from "./dock/Dock";
import { Floor } from "./floor/Floor";
import { narrowWindow } from "./look";
import { Notices } from "./Notices";
import { Panel } from "./panel/Panel";
import { Roof } from "./roof/Roof";
import { RemoveDialog } from "./RemoveDialog";
import type { RoomViewProps } from "./room";
import { SettingsDialog } from "./SettingsDialog";

/** A call: the bar on top, the pictures, the side panel, and the controls. Everything it shows comes from outside. */
export function RoomView(room: RoomViewProps) {
  const { look, ai } = room;
  const moreButton = useRef<HTMLButtonElement>(null);
  const peopleButton = useRef<HTMLButtonElement>(null);
  const microphoneButton = useRef<HTMLButtonElement>(null);
  const cameraButton = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLElement>(null);
  const isNarrow = useMedia(narrowWindow);

  const last = useRef(look);
  useLayoutEffect(() => {
    const before = last.current;
    last.current = look;
    // Whoever opens the panel wants to go on in it. The one that another layout brings along was not asked for.
    const isAskedFor = look.layout === before.layout && look.panel !== before.panel;
    if (isAskedFor && !panel.current?.contains(document.activeElement)) {
      panel.current?.querySelector<HTMLElement>(".tabs [aria-pressed=true], .heading button")?.focus();
    }
  }, [look]);

  return (
    <main className={`room view-${look.layout}`}>
      <Roof room={room} moreButton={moreButton} />
      <Notices
        notices={room.notices}
        buttons={{ microphone: microphoneButton, camera: cameraButton, requests: peopleButton }}
      />
      <div className="floor">
        <Floor room={room} covered={isNarrow && look.panel !== null} />
        {look.panel && <Panel ref={panel} room={room} panel={look.panel} opener={peopleButton} />}
      </div>
      {ai?.participant && (
        <div className="mobile-ai">
          <AiCard participant={ai.participant} actions={ai.actions} />
        </div>
      )}
      <Dock
        room={room}
        moreButton={moreButton}
        peopleButton={peopleButton}
        microphoneButton={microphoneButton}
        cameraButton={cameraButton}
      />
      {look.settings && <DevicesDialog room={room} />}
      {room.settings?.dialog && <SettingsDialog {...room.settings.dialog} />}
      {room.remove?.question && <RemoveDialog {...room.remove.question} />}
    </main>
  );
}
