import type { Person } from "../../../media";
import { Icon } from "../../parts/Icon";
import { fullName } from "../names";
import { Picture } from "./Picture";

/** The screen that somebody shares. */
export function Slides({ person }: { person: Person }) {
  return (
    <figure className="slides">
      <Screen person={person} />
    </figure>
  );
}

/** One more screen while another one is large. */
export function ScreenTile({ person }: { person: Person }) {
  return (
    <figure className="tile screen">
      <Screen person={person} />
    </figure>
  );
}

function Screen({ person }: { person: Person }) {
  return (
    <>
      {person.screen && <Picture video={person.screen} label={`${fullName(person)}の画面`} />}
      <figcaption className="nameplate">
        <Icon name="share" />
        <span className="ellipsis">{`${person.name} の画面`}</span>
      </figcaption>
    </>
  );
}
