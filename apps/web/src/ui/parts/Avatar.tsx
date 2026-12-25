import type { VideoHandle } from "../../media";
import { Video } from "./Video";

/** Whole characters: the first half of an emoji is not one. */
const first = (name: string) => [...name][0] ?? "";

/** Stands in for the picture of somebody in a large frame. */
export function Initial({ name }: { name: string }) {
  return (
    <div className="initial" aria-hidden="true">
      {first(name)}
    </div>
  );
}

type Props = {
  name: string;
  /** Their camera, if there is one to show. */
  video?: VideoHandle | null;
  small?: boolean;
};

/** Beside a name that is written out, so screen readers pass over it. */
export function Avatar({ name, video, small }: Props) {
  return (
    <span className={small ? "avatar xs" : "avatar"} aria-hidden="true">
      {video ? (
        <Video video={video} label="" />
      ) : (
        <svg viewBox="0 0 32 32">
          <rect width="32" height="32" fill="#555e7a" />
          <text x="16" y="16" dy=".36em" textAnchor="middle" fontSize="14" fill="#fff">
            {first(name)}
          </text>
        </svg>
      )}
    </span>
  );
}
