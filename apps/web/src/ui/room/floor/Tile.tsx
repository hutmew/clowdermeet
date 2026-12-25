import { useCallback } from "react";
import type { Person } from "../../../media";
import { Initial } from "../../parts/Avatar";
import { IconButton } from "../../parts/Button";
import { Icon } from "../../parts/Icon";
import { Sound } from "../../parts/Orb";
import { fullName } from "../names";
import { Picture } from "./Picture";

type Props = {
  person: Person;
  /** The button that makes them large. */
  pin?: {
    /** Is large already, so the button leads back. */
    large: boolean;
    /** Large because somebody wanted it, not because they speak. */
    pinned: boolean;
    onPress: () => void;
  };
};

/** Whose button has just gone while it had the focus. */
let left: string | null = null;

/** Somebody who gets another place gets a new button there. It takes over the focus, as <Picture> does the video. */
const useFollowingFocus = (id: string) =>
  useCallback(
    (button: HTMLButtonElement) => {
      if (left === id) button.focus();
      return () => {
        if (document.activeElement !== button) return;
        left = id;
        // By then the new place is there, if there is one.
        queueMicrotask(() => (left = null));
      };
    },
    [id],
  );

/** Somebody's camera, or their first letter. */
export function Tile({ person, pin }: Props) {
  const { id, name, isLocal, camera, speaking, voice } = person;
  const button = useFollowingFocus(id);
  return (
    <figure
      className={["tile", !camera && "offcam", speaking && "active"].filter(Boolean).join(" ")}
      aria-label={name}
    >
      {camera ? (
        <Picture video={camera} label={`${fullName(person)}の映像`} mirrored={isLocal} />
      ) : (
        <Initial name={name} />
      )}
      {pin && (
        <IconButton
          ref={button}
          icon="pin"
          label={pin.large ? "固定を解除" : `${name}を大きく表示`}
          className={pin.pinned ? "pin ico sm pinned" : "pin ico sm"}
          onClick={pin.onPress}
        />
      )}
      {/* On a large picture the button stands beside the name. */}
      <figcaption className={pin?.large ? "nameplate short" : "nameplate"}>
        {speaking ? <Sound /> : <Icon name={voice === "on" ? "mic" : "mute"} />}
        <span className="ellipsis">{name}</span>
        {isLocal && <span className="self whole">あなた</span>}
      </figcaption>
    </figure>
  );
}
