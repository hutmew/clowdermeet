import { aiName } from "../ai/ai";
import { Button } from "../parts/Button";
import { Devices } from "../parts/Devices";
import { Dialog } from "../parts/Dialog";
import { Notice } from "../parts/Notice";
import type { RoomViewProps } from "./room";

export function DevicesDialog({ room: { devices, notices, ai, actions } }: { room: RoomViewProps }) {
  const close = () => actions.setSettings(false);
  // A device that did not work. The dialog lies over the notices of the room.
  const problem = notices.find(({ id }) => id === "problem");
  const label = `${aiName}の発言を止める`;
  return (
    <Dialog title="機器の設定" onClose={close}>
      {ai?.participant?.state === "talk" && (
        <Button icon="stop" className="btn danger modal-stop" onClick={ai.actions.silence}>
          {label}
        </Button>
      )}
      {problem && <Notice problem>{problem.text}</Notice>}
      <Devices {...devices} />
      <div style={{ height: 22 }} />
      <Button className="btn primary wide" onClick={close}>
        完了
      </Button>
    </Dialog>
  );
}
