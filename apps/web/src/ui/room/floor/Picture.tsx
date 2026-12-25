import { useLayoutEffect, useRef } from "react";
import type { VideoHandle } from "../../../media";

type Props = { video: VideoHandle; label: string; mirrored?: boolean };

const elements = new WeakMap<VideoHandle, { element: HTMLVideoElement; detach: () => void }>();

/**
 * Shows a video like <Video>, but takes its element along when another layout or another speaker gives it a new place.
 * A new element would be empty until the next picture arrives. A video can be in only one place at a time.
 */
export function Picture({ video, label, mirrored = false }: Props) {
  const place = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    let found = elements.get(video);
    if (!found) {
      const element = document.createElement("video");
      // Sound goes through separate audio elements.
      Object.assign(element, { autoplay: true, playsInline: true, muted: true });
      elements.set(video, (found = { element, detach: video.attach(element) }));
    }
    const { element, detach } = found;
    place.current?.append(element);
    return () => {
      element.remove();
      // By then a new place has taken it, if there is one.
      queueMicrotask(() => {
        if (element.isConnected) return;
        elements.delete(video);
        detach();
      });
    };
  }, [video]);
  useLayoutEffect(() => {
    const element = elements.get(video)?.element;
    element?.setAttribute("aria-label", label);
    element?.classList.toggle("mirrored", mirrored);
  }, [video, label, mirrored]);
  return <span ref={place} className="picture" />;
}
