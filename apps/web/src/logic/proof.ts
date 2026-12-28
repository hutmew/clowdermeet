// Proving an address with a code from a mail: when somebody registers, has forgotten the password, or takes another
// address. What such a page knows is in the history state of its tab and nowhere else, so it is still there when a
// phone has thrown the tab away while its owner looks for the mail.
import type { AccountId, ProofToken, RegistrationLinkToken } from "../generated/protocol";

/** How far somebody is on the pages for registering and for a forgotten password. */
export type ProofState = {
  /** The first one asks for the address. */
  step: "address" | "code" | "password";
  /** From the second step on. */
  proof: ProofToken | null;
  /** What stands in the field, and later whose code it is. */
  email: string;
  /** With which they register, if they have one. */
  link: RegistrationLinkToken | null;
  /** When the last mail went out, by the clock of this computer. */
  sentAt: number;
  /** Where they wanted to go: path, query, and the part after the #. */
  next: string;
};

/** A mail with a code is on its way to an address for an account that exists. */
export type NewEmailState = Pick<ProofState, "email" | "sentAt"> & {
  proof: ProofToken;
  /** The account has this address already, and only proves it. */
  own: boolean;
  /** Whose it is. Somebody else can log in where this one was. */
  account: AccountId;
};

const text = (value: unknown) => (typeof value === "string" ? value : "");
const time = (value: unknown) => (typeof value === "number" ? value : 0);
const fields = (value: unknown) => (typeof value === "object" && value !== null ? value : {}) as Record<string, unknown>;

/**
 * Reads what a tab has kept. A step without all that it needs is the first one again. `next` comes from our own pages
 * only, and only from there: a link that somebody sends cannot say where to go after a login.
 */
export function readProof(kept: unknown): ProofState {
  const state = fields(kept);
  const [proof, email] = [text(state.proof) || null, text(state.email)];
  const isOn = proof !== null && email !== "";
  return {
    step: isOn && (state.step === "code" || state.step === "password") ? state.step : "address",
    proof: isOn ? proof : null,
    email,
    link: text(state.link) || null,
    sentAt: time(state.sentAt),
    next: ownPage(state.next),
  };
}

/** The same for another address of this account. Null if none is on its way, or only for somebody else. */
export function readNewEmail(kept: unknown, account: AccountId): NewEmailState | null {
  const state = fields(fields(kept).newEmail);
  const [proof, email] = [text(state.proof), text(state.email)];
  if (!proof || !email || state.account !== account) return null;
  return { proof, email, sentAt: time(state.sentAt), own: state.own === true, account };
}

/** Two slashes begin the address of another server. Browsers read a backslash as one, and skip a tab between them. */
const onThisServer = /^\/(?![\s/\\])/;
const ownPage = (address: unknown) => (onThisServer.test(text(address)) ? text(address) : "/");

type Address = Pick<Location, "pathname" | "search" | "hash">;

/** The page that is open, to come back to it. The part after the # belongs to it: `/app-login` has a request there. */
export const thisPage = ({ pathname, search, hash }: Address = window.location) => pathname + search + hash;

/** Every kind of space, and of the lines that people put between digits. The server leaves out the same. */
const between = /[\s\-\u{2010}-\u{2015}\u{2212}\u{ff0d}\u{30fc}\u{ff70}]/gu;
const fullWidth = /[\u{ff10}-\u{ff19}]/gu;
const eightDigits = /^[0-9]{8}$/;

/** The digits of a code, however they are typed: "1234 5678", "1234-5678" or full-width. Null if it is no code. */
export function codeIn(typed: string): string | null {
  const plain = typed.replace(between, "").replace(fullWidth, (digit) => digit.normalize("NFKC"));
  return eightDigits.test(plain) ? plain : null;
}

const afterRegister = /\/register#(.*)$/s;
const secret = /^[0-9a-f]{64}$/;

/** The secret of a link for registering. Null for everything else, also for the invite of a meeting. */
export function registrationLinkIn(typed: string): RegistrationLinkToken | null {
  const [, token = ""] = afterRegister.exec(typed.trim()) ?? [];
  return secret.test(token) ? token : null;
}

const space = /\s/;
const plainLetters = /^[\x21-\x7e]+$/;

/**
 * What can be seen without the server about an address that somebody has typed. The names are those of `addressText`.
 * `mail` is whether this server sends mail, which only reaches letters of ASCII before the @.
 */
export function addressProblem(typed: string, mail: boolean): "wrong" | "notReachable" | null {
  const email = typed.trim();
  const [before, ...after] = email.split("@");
  if (!before || !after.at(-1) || space.test(email)) return "wrong";
  return mail && !plainLetters.test(before) ? "notReachable" : null;
}

/** Which of three sentences a wait gets. */
export type Wait = "minute" | "hour" | "day";

export function waitOf(seconds = 0): Wait {
  if (seconds <= 2 * 60) return "minute";
  return seconds <= 2 * 60 * 60 ? "hour" : "day";
}

const pauseMs = 60_000;

/**
 * For how long after a mail nobody can ask for the next one, in milliseconds. A clock that has been set back
 * meanwhile holds nobody up.
 */
export const pauseLeft = (sentAt: number, now: number) =>
  sentAt > now ? 0 : Math.max(0, sentAt + pauseMs - now);
