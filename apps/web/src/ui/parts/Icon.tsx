import type { ReactNode } from "react";

/** Drawn on a grid of 24 by 24 with round lines, in the colour of the text around them. */
const paths = {
  mic: (
    <>
      <rect x="9" y="2" width="6" height="13" rx="3" />
      <path d="M5 10v2a7 7 0 0 0 14 0v-2M12 19v3" />
    </>
  ),
  mute: <path d="M9 5a3 3 0 0 1 6 0v5M9 9v3a3 3 0 0 0 5.2 2M5 10v2a7 7 0 0 0 12 5m2-4v-3M12 19v3M3 3l18 18" />,
  cam: (
    <>
      <rect x="2" y="5" width="14" height="14" rx="3" />
      <path d="m16 10 5-3q1-1 1 .5v9q0 1.5-1 .5l-5-3" />
    </>
  ),
  nocam: <path d="M8 5h5q3 0 3 3v3l5-3q1-1 1 0v9M3 5q-1 1-1 3v8q0 3 3 3h8q3 0 3-3M2 2l20 20" />,
  share: (
    <>
      <rect x="2" y="3" width="20" height="15" rx="2.5" />
      <path d="M8 22h8M12 14V7m-3.5 3.5L12 7l3.5 3.5" />
    </>
  ),
  users: (
    <>
      <circle cx="9" cy="8" r="3.75" />
      <path d="M2 20v-1c0-3 3-4.5 7-4.5s7 1.5 7 4.5v1M16 4.5c4 .7 4 6.3 0 7m2 3.5c2 .5 4 1.8 4 4v1" />
    </>
  ),
  note: (
    <path d="M19 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5q0-2 2-2h6M7 9h3m-3 4h7m-7 4h5M17.5 1q.5 5 5 5.5-4.5.5-5 5.5-.5-5-5-5.5 4.5-.5 5-5.5Z" />
  ),
  sparkle: <path d="M10 3q1 8 8 9-7 1-8 9-1-8-8-9 7-1 8-9ZM19 2v6m-3-3h6m-2 11v4m-2-2h4" />,
  settings: (
    <>
      <path d="m9.5 3 .6-1h3.8l.6 1 .4 1.7 2 1.2 2-.6 1.1.4L22 9l-.4 1.1-1.4 1.2v1.9l1.4 1.3.3 1L20 18.7l-1.1.4-2-.6-2 1.1-.5 1.6-.7.8h-3.4l-.8-.8-.4-1.6-2-1.1-2 .6-1.1-.4-2-3.3.4-1.1 1.4-1.2v-2L2.4 10 2 9l2-3.3 1.1-.4 2 .6 2-1.2Z" />
      <circle cx="12" cy="12" r="3.3" />
    </>
  ),
  full: <path d="M3 9V3h6m6 0h6v6M3 15v6h6m6 0h6v-6" />,
  grid: (
    <>
      <rect x="3" y="3" width="7" height="7" rx="1.5" />
      <rect x="14" y="3" width="7" height="7" rx="1.5" />
      <rect x="3" y="14" width="7" height="7" rx="1.5" />
      <rect x="14" y="14" width="7" height="7" rx="1.5" />
    </>
  ),
  stage: (
    <>
      <rect x="2" y="4" width="20" height="16" rx="2" />
      <path d="M16 4v16m0-11h6m-6 6h6" />
    </>
  ),
  more: (
    <g fill="currentColor" stroke="none">
      <circle cx="5" cy="12" r="1.8" />
      <circle cx="12" cy="12" r="1.8" />
      <circle cx="19" cy="12" r="1.8" />
    </g>
  ),
  leave: (
    <path fill="currentColor" stroke="none" d="M1 13.7c0-3.3 5.4-6.1 11-6.1s11 2.8 11 6.1l-.7 2a1.5 1.5 0 0 1-1.9.8l-3.5-1.3a1.6 1.6 0 0 1-1-1.6v-1.8a12 12 0 0 0-7.8 0v1.8a1.6 1.6 0 0 1-1 1.6l-3.5 1.3a1.5 1.5 0 0 1-1.9-.8Z" />
  ),
  down: <path d="m6 9 6 6 6-6" />,
  up: <path d="m6 15 6-6 6 6" />,
  right: <path d="M4 12h16m-6-6 6 6-6 6" />,
  left: <path d="M20 12H4m6-6-6 6 6 6" />,
  send: <path d="M12 20V4m-6 6 6-6 6 6" />,
  close: <path d="m6 6 12 12m0-12L6 18" />,
  check: <path d="m5 12 4 4L19 6" />,
  done: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="m8 12 3 3 5-6" />
    </>
  ),
  tasks: (
    <>
      <rect x="5" y="4" width="14" height="17" rx="2" />
      <rect x="9" y="2" width="6" height="4" rx="1" />
      <path d="m9 13 2 2 4-5" />
    </>
  ),
  hand: (
    <path d="M7 12V5a1.5 1.5 0 0 1 3 0v5-7a1.5 1.5 0 0 1 3 0v7-6a1.5 1.5 0 0 1 3 0v7-4a1.5 1.5 0 0 1 3 0v7a7 7 0 0 1-13 4l-4-6c-1-2 1.5-3.2 2.8-1.7L7 13Z" />
  ),
  pin: <path d="m14 3 7 7m-1-1-5 5-.5 4.5-9-9L10 9l5-5M10 14l-7 7" />,
  silent: <path d="M3 9h4l5-5v16l-5-5H3Zm13 0 6 6m0-6-6 6" />,
  volume: <path d="M3 9h4l5-5v16l-5-5H3Zm13 0q3 3 0 6m3-9q6 6 0 12" />,
  record: (
    <>
      <circle cx="12" cy="12" r="9" />
      <circle cx="12" cy="12" r="4" fill="currentColor" stroke="none" />
    </>
  ),
  play: <path d="m7 4 13 8-13 8Z" fill="currentColor" />,
  pause: <path d="M8 5v14m8-14v14" strokeWidth="4" />,
  stop: <rect x="5" y="5" width="14" height="14" rx="2" fill="currentColor" />,
  folder: <path d="M2 7V5a2 2 0 0 1 2-2h5l3 3h8q2 0 2 2v10q0 2-2 2H4q-2 0-2-2ZM3 9h18" />,
  copy: (
    <>
      <rect x="8" y="8" width="13" height="13" rx="2" />
      <path d="M16 5q0-2-2-2H5a2 2 0 0 0-2 2v9q0 2 2 2" />
    </>
  ),
  plus: <path d="M5 12h14M12 5v14" />,
  info: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 11v5m0-9v.5" />
    </>
  ),
  link: <path d="m9 14 6-6m-4 9-2 2a5 5 0 0 1-7-7l3-3a5 5 0 0 1 6-1m2-3 1-1a5 5 0 0 1 7 7l-3 3a5 5 0 0 1-6 1" />,
  file: <path d="M14 2H6q-2 0-2 2v16q0 2 2 2h12q2 0 2-2V8Zm0 0v6h6M8 12h8m-8 4h5" />,
  wave: <path d="M3 10v4m4-9v14m5-17v20m5-15v10m4-7v4" />,
  download: <path d="M12 3v12m-5-5 5 5 5-5M3 16v4h18v-4" />,
  cc: (
    <>
      <rect x="2" y="4" width="20" height="16" rx="3" />
      <path d="M10 10q-4-3-4 2t4 2m8-4q-4-3-4 2t4 2" />
    </>
  ),
  eye: (
    <>
      <path d="M2 12q4-6.5 10-6.5T22 12q-4 6.5-10 6.5T2 12Z" />
      <circle cx="12" cy="12" r="3" />
    </>
  ),
  noeye: <path d="M6.5 7.2Q4 9 2 12q4 6.5 10 6.5 2.7 0 5-1.3M10 5.7q1-.2 2-.2 6 0 10 6.5-1 1.6-2.3 2.9M10 10a3 3 0 0 0 4 4M3 3l18 18" />,
  search: (
    <>
      <circle cx="10.5" cy="10.5" r="7" />
      <path d="m21 21-5.5-5.5" />
    </>
  ),
  pen: <path d="m4 20 1-5L16 4q1.5-1.5 3 0l1 1q1.5 1.5 0 3L9 19Zm10-14 4 4" />,
  clock: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 7v5l3 2" />
    </>
  ),
} satisfies Record<string, ReactNode>;

export type IconName = keyof typeof paths;

export function Icon({ name, className = "" }: { name: IconName; className?: string }) {
  return (
    <svg
      className={`ic ${className}`.trim()}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {paths[name]}
    </svg>
  );
}
