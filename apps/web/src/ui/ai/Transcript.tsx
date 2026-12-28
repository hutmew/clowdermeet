import type { Match } from "../../logic/transcript";
import { Avatar } from "../parts/Avatar";
import { Orb } from "../parts/Orb";
import { Line as LineView, Marked } from "../transcript/Line";
import { aiName, type Line } from "./ai";

/** Who said what, and when. */
export function Transcript({ lines }: { lines: Line[] }) {
  return (
    <div className="log">
      {lines.map(({ id, who, time, text, mark, live, stopped }) => (
        <LineView
          key={id}
          who={
            who === "ai"
              ? { name: aiName, face: <Orb speaking={live} /> }
              : { name: who.name, face: <Avatar name={who.name} video={who.video} /> }
          }
          time={<time>{time}</time>}
          live={live}
        >
          <p>
            <Marked text={text} places={placeOf(mark, text)} />
            {stopped && <small>　発言停止</small>}
          </p>
        </LineView>
      ))}
    </div>
  );
}

function placeOf(mark: string | undefined, text: string): Match[] {
  const from = mark ? text.indexOf(mark) : -1;
  return !mark || from < 0 ? [] : [{ from, to: from + mark.length }];
}
