import type { ReactNode } from "react";
import type { RecordingTexts, Summary, TextServices } from "../../generated/protocol";
import { summaryText, transcriptText } from "../../logic/messages";
import { linesUntold, reasonText, summaryUse, wayOn } from "../../logic/transcript";
import { dateAndTime } from "../../logic/when";
import { PassingButton } from "../parts/Button";
import { Icon, type IconName } from "../parts/Icon";
import { Notice } from "../parts/Notice";
import { Moment } from "./Line";
import { Offer } from "./Offer";

type Told = Pick<RecordingTexts, "told_speech" | "told_summary">;

export type SummaryActions = {
  /** The first one, or once more after one has failed. */
  onMake: () => void;
  /** Another one. It asks first. */
  onMakeAgain: () => void;
  /** Ends the one that is being made, or takes away that one has failed. */
  onStop: () => void;
  onDelete: () => void;
};

type Props = {
  /** The one that can be read. */
  summary: Summary | null;
  texts: Pick<RecordingTexts, "summary" | "speech_by_host" | "summary_by_host"> & Told;
  services: TextServices | null;
  /** For the host and the co-hosts. */
  controls: boolean;
  /** Not while a whole new transcript comes, with which this one goes. */
  canMake: boolean;
  /** The last thing that was pressed here is on its way. */
  busy: boolean;
  /** Why the last thing that was pressed here did not work. */
  problem: string | null;
  onPlay: ((ms: number) => void) | null;
  actions: SummaryActions;
  /** The button that had the focus has gone. */
  onLostFocus: () => void;
  /** Of its heading, for screen readers. */
  level: number;
};

/** The summary of a transcript, in every state. Nothing for somebody for whom there is nothing to see or to do. */
export function SummaryView(props: Props) {
  const { summary, texts, services, controls, canMake, busy, problem, onPlay, actions, onLostFocus, level } = props;
  const state = texts.summary;
  const isWorking = state.status === "working";
  const failed = controls && state.status === "failed" ? state : null;
  // The list says it first if somebody else has deleted it.
  const shown = state.status === "none" ? null : summary;
  const makes = canMake && services?.summary ? services : null;
  const isMissing = state.status === "none" && controls && makes;
  if (!shown && !isWorking && !failed && !isMissing) return null;

  const button = (words: string, onClick: () => void) => (
    <PassingButton className="btn sm" aria-disabled={busy || undefined} {...{ onClick, onLostFocus }}>
      {words}
    </PassingButton>
  );
  const way = failed && makes ? wayOn[failed.reason] : null;
  return (
    <section className="notes summary">
      <div>
        <h3 aria-level={level}>
          <Icon name="sparkle" className="accent" />
          {summaryText.title}
          {shown && <small>{summaryText.made(dateAndTime(shown.made_at))}</small>}
        </h3>
        {isMissing && (
          <>
            <p>{summaryText.none}</p>
            {button(summaryText.make, actions.onMake)}
            <WhatIsSent {...{ texts, services: isMissing }} />
          </>
        )}
        {isWorking && (
          <div className="flex working">
            <span className="turning" aria-hidden="true" />
            <p role="status">{summaryText.working}</p>
            {controls && button(transcriptText.stop, actions.onStop)}
          </div>
        )}
        {failed && (
          <>
            <Offer problem text={summaryText.failed + reasonText(failed, "summary", services, texts)}>
              {way && button(way === "again" ? transcriptText.tryAgain : summaryText.make, actions.onMake)}
              {button(transcriptText.close, actions.onStop)}
            </Offer>
            {way && makes && <WhatIsSent {...{ texts, services: makes }} />}
          </>
        )}
        {shown?.outdated && !isWorking && (
          <Offer text={summaryText.outdated}>
            {controls && makes && !failed && button(summaryText.makeAgain, actions.onMakeAgain)}
          </Offer>
        )}
        {problem && <Notice problem>{problem}</Notice>}
        {shown && <p className="overview">{shown.overview}</p>}
      </div>
      {shown && <Parts {...{ onPlay }} summary={shown} level={level + 1} />}
      {shown && controls && !isWorking && (
        <div className="flex">
          {makes && !failed && !shown.outdated && button(summaryText.makeAgain, actions.onMakeAgain)}
          {button(summaryText.delete.open, actions.onDelete)}
        </div>
      )}
    </section>
  );
}

type SentProps = { texts: Told; services: TextServices };

/** Below the button for a summary: what goes to whom then. */
const WhatIsSent = ({ texts, services }: SentProps) => (
  <>
    <p className="helper">{summaryUse(services)}</p>
    <Untold {...{ texts, services }} />
  </>
);

/** What to know before the lines of this recording go out, if not everybody in it was told. */
export function Untold({ texts, services }: SentProps) {
  const untold = linesUntold(texts, services);
  return untold && <Notice>{untold}</Notice>;
}

type PartsProps = Pick<Props, "onPlay" | "level"> & { summary: Summary };

/** Each part only if there is something in it. */
function Parts({ summary: { topics, mentions, decisions, actions }, onPlay, level }: PartsProps) {
  const at = (ms: number | null) => ms !== null && <Moment ms={ms} onPlay={onPlay} />;
  return (
    <>
      <Part
        title={summaryText.topics}
        icon="note"
        level={level}
        className="topics"
        entries={topics}
        row={({ title, text, start_ms }) => (
          <>
            <span className="when">{at(start_ms)}</span>
            <span>
              <b>{title}</b>
              {text}
            </span>
          </>
        )}
      />
      <Part
        title={summaryText.mentions}
        icon="pin"
        level={level}
        entries={mentions}
        row={({ name, note, start_ms }) => (
          <span>
            <b>{name}</b> {note} {at(start_ms)}
          </span>
        )}
      />
      <Part
        title={summaryText.decisions}
        icon="done"
        color="good"
        level={level}
        entries={decisions}
        row={({ text, start_ms }) => (
          <span>
            {text} {at(start_ms)}
          </span>
        )}
      />
      <Part
        title={summaryText.actions}
        icon="tasks"
        color="warn"
        level={level}
        entries={actions}
        row={({ text, who, start_ms }) => (
          <span>
            {text} {who && <small>{who}</small>} {at(start_ms)}
          </span>
        )}
      />
    </>
  );
}

type PartProps<T> = {
  title: string;
  icon: IconName;
  color?: "good" | "warn" | "quiet";
  level: number;
  className?: string;
  entries: T[];
  row: (entry: T) => ReactNode;
};

function Part<T>({ title, icon, color = "quiet", level, className, entries, row }: PartProps<T>) {
  if (entries.length === 0) return null;
  return (
    <div>
      <h3 aria-level={level}>
        <Icon name={icon} className={color} />
        {title}
      </h3>
      <ul className={className}>
        {entries.map((entry, i) => (
          <li key={i}>{row(entry)}</li>
        ))}
      </ul>
    </div>
  );
}
