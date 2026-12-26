// What a tab keeps to come back as the same participant after a reload or a lost connection, or to go on waiting to be
// let in. sessionStorage is found again after a reload, and a new tab does not have it.
import type { ParticipantId, RequestToken, RoomId, SessionToken } from "./generated/protocol";
import type { DeviceChoice } from "./media";

/** What the person had on and had chosen. */
export type Choices = { microphone: boolean; camera: boolean; devices: DeviceChoice };

export type Stay = Choices & {
  invite: string;
  roomId: RoomId;
  participantId: ParticipantId;
  session: SessionToken;
  /** The one they have joined with. */
  name: string;
  /** On the server's clock. Coming back is not joining anew. */
  joinedAt: number;
  /** False until the media server has let them in for the first time. */
  hasBeenIn: boolean;
};

const key = "clowdermeet:stay";

/**
 * Whoever was away for longer has to join again. Browsers also restore tabs of last week, and that must not
 * switch the microphone on.
 */
const LONGEST_ABSENCE_MS = 5 * 60_000;

type Kept = { stay: Stay; aliveAt: number };

const readKept = () => JSON.parse(sessionStorage.getItem(key) ?? "null") as Kept | null;
const isOld = ({ aliveAt }: Kept) => Date.now() - aliveAt >= LONGEST_ABSENCE_MS;

function read(): Stay | null {
  const kept = readKept();
  return kept && !isOld(kept) ? kept.stay : null;
}

/** Not true for somebody who has left. */
export function wasAwayTooLong(): boolean {
  const kept = readKept();
  return kept !== null && isOld(kept);
}

/** Null also if this tab has since been given another link. */
export function readStay(invite: string): Stay | null {
  const stay = read();
  return stay?.invite === invite ? stay : null;
}

export const saveStay = (stay: Stay) =>
  sessionStorage.setItem(key, JSON.stringify({ stay, aliveAt: Date.now() } satisfies Kept));

export const forgetStay = () => sessionStorage.removeItem(key);

/** Also says that the person is still here. Does nothing once the stay is forgotten. */
export function remember({ devices, ...change }: Partial<Choices>) {
  const stay = read();
  if (stay) saveStay({ ...stay, ...change, devices: { ...stay.devices, ...devices } });
}

/** Somebody who has asked to come in, and waits. */
export type Asked = Choices & {
  invite: string;
  request: RequestToken;
  /** The one that the host sees. */
  name: string;
  /** On this computer's clock. */
  askedAt: number;
};

const requestKey = "clowdermeet:request";

/** The server forgets a request after this time. */
const LONGEST_WAIT_MS = 60 * 60_000;

/** Null also if this tab has since been given another link. */
export function readRequest(invite: string): Asked | null {
  const asked = JSON.parse(sessionStorage.getItem(requestKey) ?? "null") as Asked | null;
  return asked?.invite === invite && Date.now() - asked.askedAt < LONGEST_WAIT_MS ? asked : null;
}

export const keepRequest = (asked: Asked) => sessionStorage.setItem(requestKey, JSON.stringify(asked));

export const forgetRequest = () => sessionStorage.removeItem(requestKey);

const claims = new Map<ParticipantId, Promise<boolean>>();

/**
 * A duplicated tab gets a copy of sessionStorage and would throw the original out. Only the page that
 * holds this lock is the participant. The browser releases it when the page goes away.
 */
export function claim(participant: ParticipantId): Promise<boolean> {
  // Browsers have no locks on insecure addresses.
  if (!navigator.locks) return Promise.resolve(true);
  let claimed = claims.get(participant);
  if (!claimed) {
    claimed = new Promise((resolve) => {
      // A moment for the page before a reload to be gone.
      const options = { signal: AbortSignal.timeout(1000) };
      navigator.locks
        .request(`clowdermeet:${participant}`, options, () => {
          resolve(true);
          return new Promise(() => {});
        })
        .catch(() => resolve(false));
    });
    claims.set(participant, claimed);
  }
  return claimed;
}
