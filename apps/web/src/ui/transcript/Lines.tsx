import {
  memo,
  useDeferredValue,
  useLayoutEffect,
  useMemo,
  useRef,
  type FormEvent,
  type RefObject,
} from "react";
import type { LineId, Speaker, TranscriptLine } from "../../generated/protocol";
import { transcriptText } from "../../logic/messages";
import { beginsTurn, matches, maxLineLetters, type Match } from "../../logic/transcript";
import { isComposing, useFormFocus, useLostFocus } from "../hooks";
import { Avatar } from "../parts/Avatar";
import { Button, IconButton } from "../parts/Button";
import { Field, WrappingField } from "../parts/Field";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";
import { Line, Marked, Moment } from "./Line";
import type { Correcting, LinesActions, Replacing } from "./useLines";

const { lines: text, replace, cancel } = transcriptText;

/** The line that the player has come to. */
export type Played = { id: LineId | null; playing: boolean };

export type LinesProps = {
  /** At least one, in the order in which they began. */
  lines: TranscriptLine[];
  speakers: Speaker[];
  /** Null as long as nothing is open. */
  played: Played | null;
  /** Null without the file that they are played from. */
  onPlay: ((ms: number) => void) | null;
  search: string;
  correcting: Correcting | null;
  replacing: Replacing | null;
  /** To be brought into view. Another object each time. */
  near: { id: LineId } | null;
  /** Whether this person may correct lines, and it is worth it. */
  canCorrect: boolean;
  actions: LinesActions;
};

/** All lines, with searching, correcting and replacing. There can be thousands. */
export const Lines = memo(function Lines(props: LinesProps) {
  const { lines, speakers, played, onPlay, search, correcting, replacing, near, canCorrect, actions } = props;
  const field = useRef<HTMLInputElement>(null);
  // Typing does not wait for the lines.
  const wanted = useDeferredValue(search).trim();
  const names = useMemo(
    () => new Map(speakers.map(({ participant_id, display_name }) => [participant_id, display_name])),
    [speakers],
  );
  const begins = useMemo(() => beginsTurn(lines), [lines]);
  const places = useMemo(() => (wanted ? lines.map(({ text }) => matches(text, wanted)) : null), [lines, wanted]);
  const found = places?.filter(({ length }) => length > 0).length ?? null;

  const list = useRef<HTMLDivElement>(null);
  const seen = useRef(near);
  useLayoutEffect(() => {
    if (!near || near === seen.current || wanted) return;
    seen.current = near;
    bringIntoView(list.current?.querySelector<HTMLElement>(`[data-line="${near.id}"]`));
  }, [near, wanted]);

  return (
    <>
      <label className="field search">
        <Icon name="search" className="sm" />
        <input
          ref={field}
          type="search"
          autoComplete="off"
          aria-label={text.search}
          placeholder={text.search}
          value={search}
          onChange={(event) => actions.onSearch(event.target.value)}
          // This one only takes back the word that is being composed. Some browsers would empty the whole field.
          onKeyDown={(event) => event.key === "Escape" && isComposing(event.nativeEvent) && event.preventDefault()}
        />
      </label>
      {/* Always there, so that screen readers hear what comes into it. */}
      <div className="spread found">
        <span role="status">{found === null ? "" : found === 0 ? text.notFound : text.found(found)}</span>
        {!!found && canCorrect && !replacing && (
          <Button icon="pen" className="btn sm" onClick={actions.onReplace}>
            {replace.open}
          </Button>
        )}
      </div>
      {!!found && replacing && <ReplaceForm {...{ replacing, found, actions, field }} />}
      <div ref={list} className={lines.at(-1)!.start_ms < 3_600_000 ? "log lines" : "log lines hours"}>
        {lines.map((line, i) => {
          const open = correcting?.id === line.id ? correcting : null;
          const at = places?.[i];
          if (at?.length === 0 && !open) return null;
          const isPlayed = played?.id === line.id;
          return (
            <Row
              key={line.id}
              id={line.id}
              startMs={line.start_ms}
              text={line.text}
              corrected={line.corrected}
              name={names.get(line.participant_id) ?? ""}
              begins={begins[i]!}
              places={at?.length ? at : null}
              played={isPlayed && (played.playing ? "playing" : "paused")}
              correcting={open}
              canCorrect={canCorrect}
              onPlay={onPlay}
              actions={actions}
              field={field}
            />
          );
        })}
      </div>
    </>
  );
});

/**
 * The lines that are far away have only an estimated height until they come near, so the first way there can miss. The
 * focus goes there too, and shows which one it is.
 */
function bringIntoView(line: HTMLElement | null | undefined) {
  if (!line) return;
  line.focus({ preventScroll: true });
  line.scrollIntoView({ block: "center" });
  requestAnimationFrame(() => line.scrollIntoView({ block: "center" }));
}

type RowProps = {
  id: LineId;
  startMs: number;
  text: string;
  corrected: boolean;
  name: string;
  /** Name and picture stand at it, because somebody else has spoken before or some time has passed. */
  begins: boolean;
  /** Where it has what somebody is looking for. */
  places: Match[] | null;
  played: "playing" | "paused" | false;
  correcting: Correcting | null;
  canCorrect: boolean;
  onPlay: ((ms: number) => void) | null;
  actions: LinesActions;
  /** The field of the search, which has the focus when there is no line for it. */
  field: RefObject<HTMLInputElement | null>;
};

/** One of thousands, so it is only made anew when something about it is different. */
const Row = memo(function Row(row: RowProps) {
  const { id, startMs, text: said, corrected, name, begins, places, played, correcting, canCorrect } = row;
  const { onPlay, actions, field } = row;
  const isNamed = begins || places !== null;
  return (
    <Line
      data-line={id}
      data-played={played || undefined}
      tabIndex={-1}
      who={isNamed ? { name, face: <Avatar name={name} /> } : null}
      time={<Moment ms={startMs} onPlay={onPlay} />}
      live={played === "playing"}
      beside={
        places && (
          <Button className="around" onClick={() => actions.onAround(id)}>
            {text.around}
          </Button>
        )
      }
      tools={
        canCorrect &&
        !correcting && (
          <IconButton icon="pen" label={text.correct} className="ico sm pen" onClick={() => actions.onCorrect(id)} />
        )
      }
    >
      {correcting ? (
        <Correction {...{ correcting, actions, field }} now={said} />
      ) : (
        <p>
          <Marked text={said} places={places ?? []} />
          {corrected && " "}
          {corrected && <small className="corrected">{text.corrected}</small>}
        </p>
      )}
    </Line>
  );
});

type CorrectionProps = Pick<RowProps, "actions" | "field"> & {
  correcting: Correcting;
  /** What stands there at this moment. */
  now: string;
};

function Correction({ correcting, now, actions, field }: CorrectionProps) {
  const { was, typed, busy, problem } = correcting;
  const form = useFormFocus(problem);
  useLostLine(form, field);
  const late = now === was ? "" : text.late(now);
  return (
    <form
      ref={form}
      className="correction"
      onSubmit={(event) => {
        event.preventDefault();
        actions.onSave();
      }}
    >
      <WrappingField
        label={text.correct}
        hint={text.emptyHint}
        problem={late + (problem?.text ?? "") || null}
        maxLength={maxLineLetters}
        value={typed}
        onChange={actions.onType}
        onSubmit={actions.onSave}
        onCancel={actions.onGiveUp}
      />
      <div className="flex">
        <Button type="submit" className="btn primary sm" aria-disabled={busy || undefined}>
          {text.save}
        </Button>
        <Button className="btn sm" onClick={actions.onGiveUp}>
          {cancel}
        </Button>
      </div>
    </form>
  );
}

/** When the field goes, the focus is on the pen of its line, or of the next one if the line has gone with it. */
function useLostLine(form: RefObject<HTMLElement | null>, otherwise: RefObject<HTMLElement | null>) {
  const from = useRef<{ list: Element; place: number } | null>(null);
  // Before the next one, which only acts later. By then the line does not know where it was.
  useLayoutEffect(
    () => () => {
      const line = form.current?.closest("article");
      const list = line?.parentElement;
      if (list) from.current = { list, place: [...list.children].indexOf(line!) };
    },
    [form],
  );
  useLostFocus(form, () => {
    const { list, place } = from.current ?? {};
    const rows = [...(list?.children ?? [])];
    const near = [...rows.slice(place), ...rows.slice(0, place).reverse()];
    const pens = near.map((row) => row.querySelector<HTMLElement>(".pen"));
    (pens.find((pen) => pen !== null) ?? otherwise.current)?.focus();
  });
}

type ReplaceProps = Pick<RowProps, "actions" | "field"> & { replacing: Replacing; found: number };

/** One word for another in all lines that were found. */
function ReplaceForm({ replacing: { typed, busy, problem }, found, actions, field }: ReplaceProps) {
  const form = useFormFocus();
  useLostFocus(form, () => field.current?.focus());
  function submit(event: FormEvent) {
    event.preventDefault();
    actions.onReplaceAll();
  }
  return (
    <form ref={form} className="replace" onSubmit={submit}>
      <Field
        label={replace.field}
        hint={replace.hint}
        maxLength={50}
        value={typed}
        onChange={(event) => actions.onReplaceBy(event.target.value)}
      />
      {problem && <Notice problem>{problem}</Notice>}
      <div className="flex">
        <Button type="submit" className="btn primary sm" disabled={!typed.trim()} aria-disabled={busy || undefined}>
          {replace.confirm(found)}
        </Button>
        <Button className="btn sm" onClick={actions.onNotReplace}>
          {cancel}
        </Button>
      </div>
    </form>
  );
}
