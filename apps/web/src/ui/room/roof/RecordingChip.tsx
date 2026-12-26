import { useRef } from "react";
import { recordingMark } from "../../../logic/messages";
import {
  formatDuration,
  isHostOrCoHost,
  recordingChoices,
  recordingPhase,
  type RecordingChoice,
} from "../../../logic/recording";
import { useNow } from "../../hooks";
import { Icon } from "../../parts/Icon";
import { Menu, type MenuItem } from "../../parts/Menu";
import type { RoomViewProps } from "../room";

/** Whether the call is being recorded, for everybody. Hosts and co-hosts start and stop it here. */
export function RecordingChip({ room }: { room: RoomViewProps }) {
  const { me, recording, recordingBusy, look, actions } = room;
  const button = useRef<HTMLButtonElement>(null);
  const phase = recordingPhase(recording);
  const { text, title, menu } = recordingMark[phase];
  const startedAt = recording?.status === "recording" ? recording.started_at : null;
  const now = useNow(startedAt !== null);
  const time = startedAt === null ? "" : formatDuration(now - startedAt);
  const mayControl = isHostOrCoHost(me.role) && phase !== "unknown";
  const choices = mayControl ? recordingChoices[phase] : [];
  const open = look.menu === "record" && choices.length > 0;
  const idle = phase === "idle";

  const items: Record<RecordingChoice, MenuItem> = {
    audio: { icon: "mic", label: "音声のみ", onSelect: () => actions.startRecording("audio") },
    video: { icon: "cam", label: "映像あり", onSelect: () => actions.startRecording("video") },
    add_video: { icon: "cam", label: "映像も録画する", onSelect: () => actions.startRecording("video") },
    stop: { icon: "stop", label: "録画を停止", onSelect: actions.stopRecording },
  };
  const inside = (
    <>
      {idle ? (
        <Icon name="record" className="sm" />
      ) : phase === "failed" || phase === "unknown" ? (
        <Icon name="info" className="sm" />
      ) : (
        <i className="dot" />
      )}
      {text}
      {time && (
        <span className="time" role="timer">
          {time}
        </span>
      )}
      {choices.length > 0 && <Icon name="down" className="sm" />}
    </>
  );

  return (
    <>
      {/* Always there, so that screen readers announce what appears in it. */}
      <span className="unseen" role="status" data-testid="recording-notice">
        {idle ? "" : title}
      </span>
      {mayControl ? (
        <button
          ref={button}
          type="button"
          className={idle ? "rec idle" : "rec"}
          title={title}
          aria-label={title + time}
          aria-haspopup={choices.length > 0 ? "menu" : undefined}
          aria-expanded={choices.length > 0 ? open : undefined}
          aria-disabled={recordingBusy || choices.length === 0 || undefined}
          onClick={() => !recordingBusy && choices.length > 0 && actions.setMenu(open ? null : "record")}
        >
          {inside}
        </button>
      ) : (
        !idle && (
          <div className="rec" title={title}>
            {inside}
          </div>
        )
      )}
      {open && (
        <Menu
          anchor={button}
          label={menu ?? title}
          titled
          items={choices.map((choice) => items[choice])}
          onClose={() => actions.setMenu(null)}
        />
      )}
    </>
  );
}
