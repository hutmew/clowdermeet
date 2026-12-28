import { useEffect, useRef } from "react";
import type { RecordingId, RecordingSummary } from "../../generated/protocol";
import { transcriptText } from "../../logic/messages";
import { rowButtons, rowText, type RowButton } from "../../logic/transcript";
import { PassingButton } from "../parts/Button";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";

/** What can be done about the transcript of a recording in the list. */
export type TextActions = {
  /** For the host and the co-hosts. Nobody else hears that something has failed or is being made anew. */
  controls: boolean;
  /** The address of the file for saving. */
  url: (recording: RecordingSummary) => string;
  onMake: (recording: RecordingId) => void;
  onStop: (recording: RecordingId) => void;
  onOpen: (recording: RecordingId) => void;
  /** Why the last one could not be stopped. */
  problem: { recording: RecordingId; text: string } | null;
  /** The one that somebody has just read, and comes back from. The focus goes to its row. */
  cameFrom?: RecordingId | null;
};

type Props = {
  recording: RecordingSummary;
  /** Whether this server makes transcripts. It can have some from before. */
  hasService: boolean;
  actions: TextActions;
};

const buttons: Record<Exclude<RowButton, "save">, { text: string; label?: string }> = {
  make: { text: transcriptText.makeIt, label: transcriptText.make },
  stop: { text: transcriptText.stop },
  open: { text: transcriptText.open, label: transcriptText.openThis },
};

/** What was said in a recording, above its files. Nothing where there is nothing to know. */
export function TextsRow({ recording, hasService, actions }: Props) {
  const { id, texts } = recording;
  const row = useRef<HTMLLIElement>(null);
  const reader = { controls: actions.controls, hasService };
  const state = rowText(texts, reader);
  const shown = rowButtons(texts, reader);

  /** One that is pressed goes, and others come into its place. */
  const goOn = () =>
    (row.current?.querySelector<HTMLElement>("button, a") ?? document.querySelector<HTMLElement>("h1"))?.focus();
  const isBack = actions.cameFrom === id;
  useEffect(() => {
    if (isBack) goOn();
  }, [isBack]);

  if (state === null) return null;
  const press = { make: actions.onMake, stop: actions.onStop, open: actions.onOpen };
  return (
    <li ref={row}>
      <div className="file">
        <div className="type">
          <Icon name="note" />
        </div>
        <div className="grow">
          <div className="ellipsis">{transcriptText.title}</div>
          <small className="state">{state}</small>
        </div>
        {shown.map((button) =>
          button === "save" ? (
            <a
              key={button}
              className="ico sm"
              href={actions.url(recording)}
              // The server says what the file is called.
              download
              aria-label={transcriptText.saveThis}
              title={transcriptText.saveThis}
            >
              <Icon name="download" />
            </a>
          ) : (
            <PassingButton
              key={button}
              className="btn sm"
              aria-label={buttons[button].label}
              onClick={() => press[button](id)}
              onLostFocus={goOn}
            >
              {buttons[button].text}
            </PassingButton>
          ),
        )}
      </div>
      {actions.problem?.recording === id && <Notice problem>{actions.problem.text}</Notice>}
    </li>
  );
}
