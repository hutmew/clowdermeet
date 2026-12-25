import { useEffect, useRef } from "react";
import type { VideoHandle } from "../../media";

export function Video({ video, label, mirrored }: { video: VideoHandle; label: string; mirrored?: boolean }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => (ref.current ? video.attach(ref.current) : undefined), [video]);
  // Sound goes through separate audio elements.
  return <video ref={ref} className={mirrored ? "mirrored" : undefined} aria-label={label} autoPlay playsInline muted />;
}
