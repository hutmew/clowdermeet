/** Every view of the design that belongs to the web client, by page. A name may say a size at its end. */
export const names: Record<string, string[]> = {
  create: [
    "create", "create-empty", "create-full", "create-error", "create-full-scrolled", "create-added", "create-narrow",
  ],
  invites: [
    "invites", "invites-none", "invites-copied", "invites-narrow",
  ],
  prejoin: [
    "prejoin", "prejoin-guest", "prejoin-co", "prejoin-camera", "prejoin-denied", "prejoin-loading",
    "prejoin-invalid", "prejoin-error", "prejoin-devices", "prejoin-narrow", "prejoin-guest-narrow",
  ],
  room: [
    "room", "room-guest", "room-co", "room-share", "room-speak", "room-listen", "room-people", "room-devices",
    "room-records", "room-reconnect", "room-blocked", "room-denied", "room-wait", "room-off", "room-idle",
    "room-starting", "room-audio", "room-preparing", "room-stopping", "room-failed", "room-unknown", "room-stage",
    "room-stage-speak", "room-stage-listen", "room-stage-notes", "room-stage-share", "room-stage-share-speak",
    "room-tile-hover", "room-stage-pinned", "room-panel-closed", "room-transcript", "room-transcript-speak",
    "room-question", "room-captions", "room-stopped", "room-dismissed", "room-muted", "room-camera-off",
    "room-record-menu", "room-idle-menu", "room-audio-menu", "room-mic-menu", "room-camera-menu", "room-more-menu",
    "room-layout-menu", "room-devices-speak", "room-records-player", "room-starting-menu", "room-preparing-menu",
    "room-more-menu-captions", "room-transcript-stopped", "room-stage-stopped", "room-panel-closed-stopped",
    "room-narrow", "room-speak-narrow", "room-stopped-narrow", "room-share-narrow", "room-wait-narrow",
    "room-stage-narrow", "room-stage-speak-narrow", "room-notes-narrow", "room-transcript-narrow",
    "room-people-narrow", "room-records-narrow", "room-devices-narrow", "room-more-menu-narrow",
    "room-record-menu-narrow", "room-medium", "room-speak-medium", "room-share-medium", "room-stage-medium",
    "room-stage-speak-medium", "room-stage-share-medium", "room-notes-medium", "room-people-medium", "room-w900",
    "room-h740", "room-h600",
  ],
  ended: [
    "ended", "ended-lost", "ended-removed", "ended-duplicate", "ended-closed", "ended-empty", "ended-scrolled",
    "ended-narrow",
  ],
  records: [
    "records", "records-empty", "records-loading", "records-error", "records-player", "records-fileerror",
    "records-player-audio", "records-paused", "records-narrow", "records-player-narrow",
  ],
  missing: [
    "missing", "missing-narrow",
  ],
};

const sizes: Record<string, [number, number]> = {
  narrow: [390, 844],
  medium: [768, 1024],
  w900: [900, 900],
  h740: [1440, 740],
  h600: [1440, 600],
};

/** The size at which the design shows this view, and the name of the same view at the usual size. */
export function sizeOf(name: string): { width: number; height: number; base: string } {
  const [, base, end = ""] = /^(.*)-([^-]+)$/.exec(name) ?? [];
  const size = sizes[end];
  const [width, height] = size ?? [1440, 900];
  return { width, height, base: size && base ? base : name };
}
