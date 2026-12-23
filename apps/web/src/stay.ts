// What a tab keeps to come back as the same participant after a reload or a lost connection.
// sessionStorage is found again after a reload, and a new tab does not have it.
import type { ParticipantId, RoomId, SessionToken } from "./generated/protocol";
import type { DeviceChoice } from "./media";

/** What the person had on and had chosen. */
export type Choices = { microphone: boolean; camera: boolean; devices: DeviceChoice };

export type Stay = Choices & {
  invite: string;
  roomId: RoomId;
  participantId: ParticipantId;
  session: SessionToken;
};

const key = "ai-meet:stay";

const read = () => JSON.parse(sessionStorage.getItem(key) ?? "null") as Stay | null;

/** Null also if this tab has since been given another link. */
export function readStay(invite: string): Stay | null {
  const stay = read();
  return stay?.invite === invite ? stay : null;
}

export const saveStay = (stay: Stay) => sessionStorage.setItem(key, JSON.stringify(stay));

export const forgetStay = () => sessionStorage.removeItem(key);

/** Does nothing once the stay is forgotten. */
export function remember({ devices, ...change }: Partial<Choices>) {
  const stay = read();
  if (stay) saveStay({ ...stay, ...change, devices: { ...stay.devices, ...devices } });
}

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
        .request(`ai-meet:${participant}`, options, () => {
          resolve(true);
          return new Promise(() => {});
        })
        .catch(() => resolve(false));
    });
    claims.set(participant, claimed);
  }
  return claimed;
}
