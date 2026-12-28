import { Fragment, type ComponentProps, type ReactNode } from "react";
import { transcriptText } from "../../logic/messages";
import { describeDuration, formatDuration } from "../../logic/recording";
import type { Match } from "../../logic/transcript";
import { Sound } from "../parts/Orb";

type Props = Omit<ComponentProps<"article">, "className"> & {
  /** Null where the same person goes on. The time then stands in place of the picture. */
  who: { name: string; face: ReactNode } | null;
  time: ReactNode;
  /** It can be heard at this moment. */
  live?: boolean;
  /** Something to press in the row of the name, at its end. */
  beside?: ReactNode;
  /** Something to press at the right of it all. */
  tools?: ReactNode;
  /** What was said. */
  children: ReactNode;
};

/** One line: who said it, when and what. */
export function Line({ who, time, live, beside, tools, children, ...article }: Props) {
  if (!who) {
    return (
      <article className="message goes-on" {...article}>
        <span className="when">
          {time}
          {live && <Sound />}
        </span>
        <div>{children}</div>
        {tools}
      </article>
    );
  }
  return (
    <article className="message" {...article}>
      {who.face}
      <div>
        <div className="row">
          <b className="ellipsis">{who.name}</b>
          {live && <Sound />}
          {time}
          {beside}
        </div>
        {children}
      </div>
      {tools}
    </article>
  );
}

/** A text with these places marked. */
export function Marked({ text, places }: { text: string; places: Match[] }) {
  return (
    <>
      {places.map(({ from, to }, i) => (
        <Fragment key={from}>
          {text.slice(places[i - 1]?.to ?? 0, from)}
          <mark>{text.slice(from, to)}</mark>
        </Fragment>
      ))}
      {text.slice(places.at(-1)?.to ?? 0)}
    </>
  );
}

type MomentProps = {
  /** Milliseconds since the recording began. */
  ms: number;
  /** Null if there is nothing to play: then it is plain text. */
  onPlay: ((ms: number) => void) | null;
};

/** When something was said, and what plays it from there. */
export function Moment({ ms, onPlay }: MomentProps) {
  const time = formatDuration(ms);
  if (!onPlay) return <time>{time}</time>;
  return (
    <button type="button" className="moment" onClick={() => onPlay(ms)}>
      <time aria-hidden="true">{time}</time>
      <span className="unseen">{transcriptText.lines.playFrom(describeDuration(ms))}</span>
    </button>
  );
}
