import { Avatar } from "../parts/Avatar";
import { Orb, Sound } from "../parts/Orb";
import { aiName, type Line } from "./ai";

/** Who said what, and when. */
export function Transcript({ lines }: { lines: Line[] }) {
  return (
    <div className="log">
      {lines.map(({ id, who, time, text, mark, live, stopped }) => (
        <article key={id} className="message">
          {who === "ai" ? <Orb speaking={live} /> : <Avatar name={who.name} video={who.video} />}
          <div>
            <div className="row">
              <b className="ellipsis">{who === "ai" ? aiName : who.name}</b>
              {live && <Sound />}
              <time>{time}</time>
            </div>
            <p>
              <Marked text={text} mark={mark} />
              {stopped && <small>　発言停止</small>}
            </p>
          </div>
        </article>
      ))}
    </div>
  );
}

function Marked({ text, mark }: { text: string; mark?: string }) {
  const at = mark ? text.indexOf(mark) : -1;
  if (!mark || at < 0) return text;
  return (
    <>
      {text.slice(0, at)}
      <mark>{mark}</mark>
      {text.slice(at + mark.length)}
    </>
  );
}
