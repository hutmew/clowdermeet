import { useRef, useState, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import type { RecordingSummary, TextServices, TranscriptState } from "../../generated/protocol";
import { fileLabels, transcriptText } from "../../logic/messages";
import { describeDuration } from "../../logic/recording";
import { holesText, reasonText, wayOn } from "../../logic/transcript";
import { dateAndTime } from "../../logic/when";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { Button, IconButton, PassingButton } from "../parts/Button";
import { Icon } from "../parts/Icon";
import { Menu, type MenuItem } from "../parts/Menu";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { Sentences } from "../parts/Sentences";
import { NotPlayed, PlayerView, type Player } from "../records/Player";
import { Lines, type LinesProps } from "./Lines";
import { Offer } from "./Offer";
import { SummaryView, type SummaryActions } from "./SummaryView";
import type { Reading } from "./useReading";

export type Place =
  /** Outside a call. `title` is that of the meeting. `account` is absent after a call, where nobody needs a login. */
  | { kind: "page"; title: string; account?: AccountMenu }
  /** During a call, in place of the list of recordings. */
  | { kind: "panel" };

export type TranscriptActions = {
  /** Opens the dialog, for the first one or for one in place of another. */
  onMake: () => void;
  /** Goes on with what has failed, or with what is missing. */
  onRetry: () => void;
  /** Ends what is being made, or takes away what has failed. Asks first where something is lost. */
  onStop: () => void;
  onDelete: () => void;
  summary: SummaryActions;
};

/** A button that asks no question first. */
export type Pressed = {
  /** The server has not answered yet. */
  isAsking: boolean;
  /** Why it did not work. Null also as long as nobody can see what it did. */
  problem: string | null;
};

export const isOnItsWay = (pressed: Pressed | null) => pressed !== null && pressed.problem === null;

export type TranscriptViewProps = {
  place: Place;
  onBack: () => void;
  /** The heading, which has the focus first, and whenever the button that had it is gone. */
  heading: RefObject<HTMLHeadingElement | null>;
  /** From the list, with how far everything is. */
  recording: RecordingSummary;
  services: TextServices | null;
  /** For the host and the co-hosts. */
  controls: boolean;
  reading: Reading;
  /** The address of the file for saving. */
  saveUrl: string;
  /** The file with everybody's voice. Null if it was lost, and then nothing can be played. */
  mix: { url: string; player: Player; onToggle: () => void } | null;
  lines: Pick<LinesProps, "played" | "onPlay" | "search" | "correcting" | "replacing" | "near" | "actions">;
  /** What was pressed last about each of the two. */
  pressed: Record<"transcript" | "summary", Pressed | null>;
  actions: TranscriptActions;
  /** A question or the dialog before a new one is made. */
  dialog?: ReactNode;
};

/** What was said in a recording: on a page, or in the side panel of a call. */
export function TranscriptView(props: TranscriptViewProps) {
  const { place, onBack, heading, dialog } = props;
  const back = (
    <Button icon="left" className={place.kind === "panel" ? "btn sm fit" : "btn sm"} onClick={onBack}>
      {transcriptText.back}
    </Button>
  );
  // Outside the side panel, whose rules would reach into it.
  const over = dialog && createPortal(dialog, document.body);
  if (place.kind === "panel") {
    return (
      <section className="transcript" aria-label={transcriptText.title}>
        {back}
        <h2 ref={heading} tabIndex={-1}>
          {transcriptText.title}
        </h2>
        <div className="files">
          <Content {...props} level={3} />
        </div>
        {over}
      </section>
    );
  }
  return (
    <Outside beside={place.account && <AccountButton {...place.account} />}>
      <main className="archive transcript">
        <div className="spread heading">
          <div>
            <small className="ellipsis">{place.title}</small>
            <h1 ref={heading} tabIndex={-1}>
              {transcriptText.title}
            </h1>
          </div>
          {back}
        </div>
        <div className="files">
          <Content {...props} level={2} />
        </div>
        {over}
      </main>
    </Outside>
  );
}

type ContentProps = TranscriptViewProps & {
  /** Of the headings in it, for screen readers. */
  level: number;
};

function Content(props: ContentProps) {
  const { recording, reading, mix } = props;
  const isThere = recording.texts.transcript.status === "complete" && reading.kind === "there";
  return (
    <>
      <Head {...props} />
      {isThere && (reading.text.lines.length > 0 || reading.text.summary) && (
        <p className="helper">{transcriptText.byAi}</p>
      )}
      {mix && <Playing {...mix} label={fileLabels(recording.files)[recording.files.findIndex(isMix)]!} />}
      <State {...props} />
    </>
  );
}

const isMix = ({ kind }: RecordingSummary["files"][number]) => kind.type === "mixed_audio";

/** Which recording it is, and what can be done with all of it. */
function Head({ recording, reading, services, controls, saveUrl, actions }: ContentProps) {
  const { started_at, ended_at, texts } = recording;
  const more = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(false);
  const { transcript } = texts;
  const isThere = transcript.status === "complete";
  const canBeSaved = isThere && (reading.kind === "there" ? reading.text.lines.length : transcript.lines) > 0;
  const items: MenuItem[] = [{ label: transcriptText.delete.open, onSelect: actions.onDelete }];
  if (services && !isBeingMade(transcript)) items.unshift({ label: transcriptText.makeAgain, onSelect: actions.onMake });
  return (
    <div className="spread file-head">
      <p>
        {`${dateAndTime(started_at)} `}
        <small>{`・ ${describeDuration(ended_at - started_at)}`}</small>
      </p>
      <div className="row">
        {canBeSaved && (
          // The server says what the file is called.
          <a className="btn sm" href={saveUrl} download aria-label={transcriptText.saveThis}>
            <Icon name="download" />
            {transcriptText.save}
          </a>
        )}
        {controls && isThere && (
          <IconButton
            ref={more}
            icon="more"
            label={transcriptText.more}
            aria-haspopup="menu"
            aria-expanded={isOpen}
            onClick={() => setOpen(!isOpen)}
          />
        )}
      </div>
      {isOpen && controls && isThere && (
        <Menu anchor={more} label={transcriptText.more} items={items} onClose={() => setOpen(false)} />
      )}
    </div>
  );
}

/** Whether a transcript is on its way, whatever is there already. */
const isBeingMade = (transcript: TranscriptState) =>
  transcript.status === "complete"
    ? transcript.making !== null && transcript.making.state.status !== "failed"
    : transcript.status === "waiting" || transcript.status === "working";

/** It appears with the first press on a time, and stays in sight. */
function Playing({ player, url, onToggle, label }: NonNullable<ContentProps["mix"]> & { label: string }) {
  if (player.failed === url) return <NotPlayed />;
  if (player.open?.url !== url) return null;
  return (
    <div className="playing" role="group" aria-label={label}>
      <small aria-hidden="true">{label}</small>
      <PlayerView player={player} open={player.open} label={label} video={false} onToggle={onToggle} />
    </div>
  );
}

/** What there is to read, or why there is nothing. */
function State(props: ContentProps) {
  const { recording, services, controls, pressed, actions, reading, heading } = props;
  const { transcript } = recording.texts;
  const toHeading = () => heading.current?.focus();
  const busy = isOnItsWay(pressed.transcript);
  const problem = pressed.transcript?.problem && <Notice problem>{pressed.transcript.problem}</Notice>;
  const button = (words: string, onClick: () => void) =>
    controls && (
      <PassingButton aria-disabled={busy || undefined} onClick={onClick} onLostFocus={toHeading}>
        {words}
      </PassingButton>
    );

  switch (transcript.status) {
    case "none":
      return (
        <Empty text={transcriptText.none} also={problem}>
          {services && button(transcriptText.make, actions.onMake)}
        </Empty>
      );
    case "waiting":
    case "working":
      return (
        <Empty
          text={transcript.status === "waiting" ? transcriptText.waiting : transcriptText.working(transcript.percent)}
          goesOn
          also={problem}
        >
          {button(transcriptText.stop, actions.onStop)}
        </Empty>
      );
    case "failed": {
      const way = services && wayOn[transcript.reason];
      return (
        <Empty icon="info" text={reasonText(transcript, "transcript", services, recording.texts)} also={problem}>
          {way === "again" && button(transcriptText.tryAgain, actions.onRetry)}
          {way === "anew" && button(transcriptText.make, actions.onMake)}
          {button(transcriptText.delete.open, actions.onDelete)}
        </Empty>
      );
    }
  }
  if (reading.kind === "loading") return <Empty text={transcriptText.loading} />;
  if (reading.kind === "failed") {
    return (
      <Empty icon="info" text={transcriptText.loadFailed}>
        <Button onClick={reading.onReload}>{transcriptText.reload}</Button>
      </Empty>
    );
  }
  return <Written {...props} text={reading.text} {...{ transcript, busy, problem, toHeading }} />;
}

type EmptyProps = {
  icon?: "note" | "info";
  text: string;
  /** Something is being made. Nobody wants to hear each per cent of it. */
  goesOn?: boolean;
  /** What did not work about it. */
  also?: ReactNode;
  children?: ReactNode;
};

/** In place of the lines. */
const Empty = ({ icon = "note", text, goesOn, also, children }: EmptyProps) => (
  <div className="empty">
    <Icon name={icon} />
    <p role={icon === "info" ? "alert" : goesOn ? undefined : "status"}>
      <Sentences>{text}</Sentences>
    </p>
    {goesOn && <p className="helper">{transcriptText.goesOn}</p>}
    {children && <div className="flex choices">{children}</div>}
    {also}
  </div>
);

type WrittenProps = ContentProps & {
  transcript: TranscriptState & { status: "complete" };
  text: (Reading & { kind: "there" })["text"];
  busy: boolean;
  problem: ReactNode;
  toHeading: () => void;
};

function Written(props: WrittenProps) {
  const { transcript, text, recording, services, controls, pressed, actions, busy, problem, toHeading, lines, level } =
    props;
  const { texts } = recording;
  const { making } = transcript;
  // Whatever is done to this one is gone when a whole new one comes.
  const isReplaced = making?.whole === true && making.state.status !== "failed";
  const holes = holesText(text.holes, text.speakers);
  const button = (words: string, onClick: () => void) => (
    <PassingButton className="btn sm" aria-disabled={busy || undefined} {...{ onClick }} onLostFocus={toHeading}>
      {words}
    </PassingButton>
  );
  return (
    <>
      {controls && making && <Beside {...{ making, recording, services, actions, button }} />}
      {problem}
      {text.lines.length > 0 && (
        <SummaryView
          summary={text.summary}
          texts={texts}
          services={services}
          controls={controls}
          canMake={!isReplaced}
          busy={isOnItsWay(pressed.summary)}
          problem={pressed.summary?.problem ?? null}
          onPlay={lines.onPlay}
          actions={actions.summary}
          onLostFocus={toHeading}
          level={level}
        />
      )}
      {text.lines.length === 0 && !holes && <Empty text={transcriptText.silent} />}
      {(text.lines.length > 0 || holes) && (
        <section className="said-lines">
          <h3 aria-level={level}>{transcriptText.lines.title}</h3>
          {holes && (
            <Offer text={holes}>
              {controls && transcript.may_fill && !making && button(transcriptText.tryAgain, actions.onRetry)}
            </Offer>
          )}
          {text.lines.length > 0 && (
            <Lines {...lines} lines={text.lines} speakers={text.speakers} canCorrect={controls && !isReplaced} />
          )}
        </section>
      )}
    </>
  );
}

type BesideProps = Pick<ContentProps, "recording" | "services" | "actions"> & {
  making: NonNullable<WrittenProps["transcript"]["making"]>;
  button: (words: string, onClick: () => void) => ReactNode;
};

/** What is being made beside the transcript that is there, or has failed. */
function Beside({ making: { whole, state }, recording, services, actions, button }: BesideProps) {
  const words = whole ? transcriptText.again : transcriptText.parts;
  if (state.status === "failed") {
    return (
      <Offer problem text={words.failed + reasonText(state, "transcript", services, recording.texts)}>
        {/* For a whole new one there is the menu. */}
        {services && wayOn[state.reason] === "again" && button(transcriptText.tryAgain, actions.onRetry)}
        {button(whole ? transcriptText.again.keep : transcriptText.close, actions.onStop)}
      </Offer>
    );
  }
  const keeps = whole ? transcriptText.again.keeps : "";
  return (
    <Offer text={(state.status === "waiting" ? words.waiting : words.working(state.percent)) + keeps}>
      {button(transcriptText.stop, actions.onStop)}
    </Offer>
  );
}
