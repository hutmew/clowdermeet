import type { RefObject } from "react";
import { roleName } from "../../../logic/messages";
import { Avatar } from "../../parts/Avatar";
import { Button, IconButton } from "../../parts/Button";
import type { RoomViewProps } from "../room";
import { DeviceControl } from "./DeviceControl";
import { MoreMenu } from "./MoreMenu";

type Props = {
  room: RoomViewProps;
  moreButton: RefObject<HTMLButtonElement | null>;
  peopleButton: RefObject<HTMLButtonElement | null>;
  microphoneButton: RefObject<HTMLButtonElement | null>;
  cameraButton: RefObject<HTMLButtonElement | null>;
};

/** The controls at the bottom. */
export function Dock({ room, moreButton, peopleButton, microphoneButton, cameraButton }: Props) {
  const { me, others, micOn, micSent, cameraOn, screenOn, devices, leaving, look, ai, actions } = room;
  const count = `${others.length + 1}${ai?.participant ? " + AI" : ""}`;
  const showsNotes = look.panel === "notes" || look.panel === "log";
  const hasNotes = Boolean(ai?.notes || ai?.transcript);
  const control = (selected: boolean, more = "") => `control${selected ? " selected" : ""}${more}`;
  return (
    <footer className="dock">
      <div className="my flex">
        <Avatar name={me.name} video={me.camera} />
        <div className="grow">
          <b className="ellipsis">{me.name}</b>
          <small>{me.role && roleName[me.role]}</small>
        </div>
      </div>
      <div className="controls" role="group" aria-label="通話の操作">
        <DeviceControl
          button={microphoneButton}
          icon={micOn ? "mic" : "mute"}
          label={micOn ? "ミュートする" : "ミュートを解除"}
          // Somebody whom nobody hears must not look as if they were heard.
          off={!micSent}
          onPress={() => actions.setMicrophone(!micOn)}
          menu={{ name: "microphone", icon: "mic", title: "マイク", field: devices.microphone }}
          onPick={(id) => actions.pickDevice("audioinput", id)}
          look={look}
          actions={actions}
        />
        <DeviceControl
          button={cameraButton}
          icon={cameraOn ? "cam" : "nocam"}
          label={cameraOn ? "カメラを切る" : "カメラを入れる"}
          // The same for somebody whose camera is still opening, and whom nobody sees.
          off={!me.camera}
          onPress={() => actions.setCamera(!cameraOn)}
          menu={{ name: "camera", icon: "cam", title: "カメラ", field: devices.camera }}
          onPick={(id) => actions.pickDevice("videoinput", id)}
          look={look}
          actions={actions}
        />
        <i className="rule" />
        <IconButton
          icon="share"
          label={screenOn ? "共有を停止" : "画面を共有"}
          className={control(screenOn)}
          onClick={() => actions.setShare(!screenOn)}
        />
        <IconButton
          ref={peopleButton}
          icon="users"
          label="参加者"
          aria-label={`参加者 ${count}`}
          className={control(look.panel === "people")}
          aria-expanded={look.panel === "people"}
          onClick={() => actions.setPanel(look.panel === "people" ? null : "people")}
        >
          <span className="count">{count}</span>
          {Boolean(room.requests?.list.length) && <span className="ping" data-addition="requests" />}
        </IconButton>
        {hasNotes && (
          <IconButton
            icon="note"
            label="AI ノートと発言録"
            className={control(showsNotes)}
            aria-expanded={showsNotes}
            onClick={() => actions.setPanel(showsNotes ? null : ai?.notes ? "notes" : "log")}
          >
            {!look.panel && ai?.participant?.state === "hand" && <span className="ping" />}
          </IconButton>
        )}
        {ai?.caption !== undefined && (
          <IconButton
            icon="cc"
            label="字幕"
            className={control(look.captions, " captions")}
            aria-pressed={look.captions}
            onClick={() => actions.setCaptions(!look.captions)}
          />
        )}
        <MoreMenu room={room} button={moreButton} />
      </div>
      <Button icon="leave" className="leave" aria-disabled={leaving || undefined} onClick={actions.leave}>
        退出
      </Button>
    </footer>
  );
}
