import type { RoomId } from "../generated/protocol";

/** The addresses of the pages. */
export const pages = {
  home: "/",
  /** For joining with a link that somebody has received. */
  link: "/?link",
  create: "/new",
  settings: "/settings",
  accounts: "/accounts",
  password: "/password",
  /** The desktop app opens it. */
  appLogin: "/app-login",
  meeting: (room: RoomId) => `/meetings/${encodeURIComponent(room)}`,
  /** The same right after it was made. */
  created: (room: RoomId) => `/meetings/${encodeURIComponent(room)}#created`,
  recordings: (room: RoomId) => `/meetings/${encodeURIComponent(room)}/recordings`,
};
