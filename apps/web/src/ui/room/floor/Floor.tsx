import { AiCard } from "../../ai/AiCard";
import { Caption } from "../../ai/Caption";
import type { Person } from "../../../media";
import type { RoomViewProps } from "../room";
import { nearlySquare, smallPlaces } from "./places";
import { ScreenTile, Slides } from "./Slides";
import { Tile } from "./Tile";
import { Waiting } from "./Waiting";

type Props = {
  room: RoomViewProps;
  /** The side panel lies over all of it, so nothing in it can be seen or used. */
  covered: boolean;
};

/** The pictures: everybody in the same size, or one person or a shared screen large and the others small. */
export function Floor({ room, covered }: Props) {
  const { me, others, speaker, look, ai, actions } = room;
  if (others.length === 0) return <Alone me={me} covered={covered} />;

  const everybody = [...others, me];
  const [shared, ...alsoShared] = everybody.filter((person) => person.screen);
  const large = [look.pinned, speaker, others[0]?.id]
    .map((id) => everybody.find((person) => person.id === id))
    .find((person) => person !== undefined);
  const onStage = look.layout === "stage";
  const card = ai?.participant && <AiCard participant={ai.participant} actions={ai.actions} />;
  const caption = look.captions && ai?.caption && <Caption {...ai.caption} />;

  const tile = (person: Person) => {
    const isLarge = onStage && person === large;
    return (
      <Tile
        key={person.id}
        person={person}
        // Beside a shared screen nobody can be large.
        pin={
          shared
            ? undefined
            : {
                large: isLarge,
                pinned: isLarge && person.id === look.pinned,
                onPress: () => actions.pin(isLarge ? null : person.id),
              }
        }
      />
    );
  };

  if (!onStage && !shared) {
    const { long, short } = nearlySquare(everybody.length);
    // Four are two by two in every window.
    const fitted = everybody.length !== 4;
    return (
      <div className="stage stackstage" inert={covered}>
        <div
          className={fitted ? "videos fitted" : "videos"}
          style={fitted ? ({ "--long": long, "--short": short } as object) : undefined}
        >
          {everybody.map(tile)}
        </div>
        {!look.panel && card}
        {caption}
      </div>
    );
  }

  const small = shared ? everybody : everybody.filter((person) => person !== large);
  const { places, amount } = smallPlaces(small.length + alsoShared.length);
  const row = amount === "many" ? "minmax(79px,1fr)" : "minmax(0,1fr)";
  return (
    <div className={onStage ? "stage" : "stage stackstage"} inert={covered}>
      <div className={shared && caption ? "big presenting" : "big"}>
        {shared ? <Slides person={shared} /> : large && tile(large)}
        {caption}
      </div>
      <div
        className={`${onStage ? "film" : "strip"} ${amount}`}
        style={
          onStage ? { gridTemplateRows: `repeat(${places},${row})${card ? " minmax(79px,1fr)" : ""}` } : undefined
        }
        // It may scroll then, and beside a shared screen nothing in it can take the focus.
        {...(shared && amount === "many" && { tabIndex: 0, role: "group", "aria-label": "参加者の映像" })}
      >
        {small.map(tile)}
        {alsoShared.map((person) => (
          <ScreenTile key={person.id} person={person} />
        ))}
        {onStage && card}
      </div>
      {!onStage && !look.panel && card}
    </div>
  );
}

function Alone({ me, covered }: { me: Person; covered: boolean }) {
  return (
    <div className="stage" inert={covered}>
      {me.screen || me.camera ? (
        <div className="big">{me.screen ? <Slides person={me} /> : <Tile person={me} />}</div>
      ) : (
        <Waiting me={me} />
      )}
    </div>
  );
}
