import { useRef, type ReactNode } from "react";
import type { Person } from "../../../media";
import { roleName } from "../../../logic/messages";
import { canRemove } from "../../../logic/roles";
import { useLostFocus } from "../../hooks";
import { aiName } from "../../ai/ai";
import { aiStateName } from "../../ai/AiCard";
import { Avatar } from "../../parts/Avatar";
import { IconButton } from "../../parts/Button";
import { Icon } from "../../parts/Icon";
import { Orb, Sound } from "../../parts/Orb";
import { fullName } from "../names";
import type { RoomViewProps } from "../room";
import { focusLists } from "./focus";

export const peopleTitle = ({ others, ai }: RoomViewProps) =>
  `参加者　${others.length + 1}人${ai?.participant ? " ＋ AI 1名" : ""}`;

/** Everybody in the call, oneself first. */
export function People({ room }: { room: RoomViewProps }) {
  const { me, others, ai, remove } = room;
  return (
    <section aria-label={peopleTitle(room)}>
      <div className="people" role="list">
        {[me, ...others].map((person) => (
          <Row key={person.id} person={person}>
            {remove &&
              (!person.isLocal && canRemove(me.role, person.role) ? (
                <RemoveButton person={person} onAsk={remove.onAsk} />
              ) : (
                // Keeps the microphones below each other.
                <i className="nobutton" data-addition="remove" />
              ))}
          </Row>
        ))}
        {ai?.participant && (
          <div className="person" role="listitem">
            <Orb speaking={ai.participant.state === "talk"} />
            <div className="grow">
              <b>{aiName}</b> <span className="tag">AI</span>
              <small>{`音声で参加　${aiStateName[ai.participant.state]}`}</small>
            </div>
          </div>
        )}
      </div>
    </section>
  );
}

const voiceName: Record<Person["voice"], string> = { on: "マイクON", muted: "ミュート中", absent: "音声なし" };

function Row({ person, children }: { person: Person; children: ReactNode }) {
  const { name, role, camera, speaking, voice } = person;
  // Not the same as muted: nobody hears them, and they may not know it. So it is written out.
  const silent = voice === "absent";
  return (
    <div className="person" role="listitem">
      <Avatar name={name} video={camera} />
      <div className="grow">
        <div className="ellipsis name">{fullName(person)}</div>
        <small>{[role && roleName[role], silent && voiceName.absent].filter(Boolean).join("　")}</small>
      </div>
      {speaking && <Sound />}
      <Icon name={voice === "on" ? "mic" : "mute"} className="quiet" />
      {!silent && <span className="unseen">{voiceName[voice]}</span>}
      {children}
    </div>
  );
}

function RemoveButton({ person, onAsk }: { person: Person; onAsk: (person: Person) => void }) {
  const button = useRef<HTMLButtonElement>(null);
  // They have gone, and their line with them.
  useLostFocus(button, focusLists);
  return (
    <IconButton
      ref={button}
      icon="close"
      label={`${person.name}さんを退出させる`}
      data-addition="remove"
      onClick={() => onAsk(person)}
    />
  );
}
