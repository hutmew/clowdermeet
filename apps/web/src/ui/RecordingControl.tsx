import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { startRecording, stopRecording, toApiFailure } from "../api";
import type { RecordingMode, RecordingState, Role, SessionToken } from "../generated/protocol";
import { apiMessage } from "../logic/messages";
import { formatDuration, recordingControls } from "../logic/recording";
import { useNow } from "./hooks";

type Props = {
  state: RecordingState | null;
  role: Role;
  roomId: string;
  session: SessionToken;
};

/** Hidden from guests here; the server is what actually refuses them. */
export function RecordingControl({ state, role, roomId, session }: Props) {
  const controls = recordingControls(state, role);
  const [menuOpen, setMenuOpen] = useState(false);
  const [starting, setStarting] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const elapsedId = useId();
  const startedAt = controls.kind === "stop" ? controls.startedAt : null;
  const now = useNow(startedAt !== null);
  const showMenu = menuOpen && controls.kind === "start";

  useEffect(() => {
    if (controls.kind !== "start") setMenuOpen(false);
  }, [controls.kind]);
  useEffect(() => {
    if (showMenu) menu.current?.querySelector("button")?.focus();
  }, [showMenu]);

  if (controls.kind === "none") return null;

  // A start that is still waiting must not keep anybody from stopping.
  const disabled = controls.kind === "stopping" || stopping || (controls.kind === "start" && starting);

  async function send(setPending: (pending: boolean) => void, action: () => Promise<unknown>) {
    setMenuOpen(false);
    setPending(true);
    setError(null);
    // The button that stays on screen, so that keyboard focus is not lost.
    trigger.current?.focus();
    try {
      // The new state reaches every client, this one included, through the room.
      await action();
    } catch (e) {
      setError(apiMessage(toApiFailure(e)));
    } finally {
      setPending(false);
    }
  }

  function start(mode: RecordingMode) {
    if (starting || stopping) return;
    void send(setStarting, () => startRecording(roomId, session, mode));
  }

  function press() {
    if (disabled) return;
    if (controls.kind === "start") setMenuOpen((open) => !open);
    else void send(setStopping, () => stopRecording(roomId, session));
  }

  function onMenuKey(event: KeyboardEvent) {
    const items = [...(menu.current?.querySelectorAll("button") ?? [])];
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    const moves: Record<string, number> = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      Home: 0,
      End: items.length - 1,
    };
    const next = moves[event.key];
    if (next !== undefined) {
      event.preventDefault();
      items.at(next % items.length)?.focus();
    } else if (event.key === "Escape") {
      setMenuOpen(false);
      trigger.current?.focus();
    }
  }

  return (
    <div
      className="recording-control"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setMenuOpen(false);
      }}
    >
      <button
        ref={trigger}
        type="button"
        className={`record ${controls.kind}`}
        aria-label={controls.kind === "start" ? "録画を開始" : undefined}
        aria-haspopup={controls.kind === "start" ? "menu" : undefined}
        aria-expanded={controls.kind === "start" ? showMenu : undefined}
        aria-describedby={controls.kind === "stop" ? elapsedId : undefined}
        aria-disabled={disabled}
        onClick={press}
      >
        <span className={controls.kind === "start" ? "record-dot" : "stop-square"} aria-hidden="true" />
        {controls.kind === "start" && <span>録画</span>}
        {controls.kind === "stop" && <span>録画を停止</span>}
        {controls.kind === "stopping" && <span>停止しています</span>}
      </button>
      {controls.kind === "stop" && (
        <span id={elapsedId} className="elapsed" data-testid="elapsed">
          {startedAt === null ? "開始中" : formatDuration(now - startedAt)}
        </span>
      )}
      {showMenu && (
        <div ref={menu} className="menu" role="menu" aria-label="録画の種類" onKeyDown={onMenuKey}>
          <button type="button" role="menuitem" tabIndex={-1} onClick={() => start("audio")}>
            音声のみ
          </button>
          <button type="button" role="menuitem" tabIndex={-1} onClick={() => start("video")}>
            映像あり
          </button>
        </div>
      )}
      {controls.kind === "stop" && controls.canAddVideo && (
        <button type="button" aria-disabled={starting || stopping} onClick={() => start("video")}>
          映像も録画する
        </button>
      )}
      <span role="alert" className="error floating">
        {error}
      </span>
    </div>
  );
}
