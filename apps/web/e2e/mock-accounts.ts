// The accounts of the mock server, and the logins to them. Everything is kept as it is, passwords too: they are
// made up for the tests. How somebody gets an account or another address is in mock-registering.ts.
import { createHash, randomBytes, randomUUID } from "node:crypto";
import type {
  Account,
  ApiError,
  AppLoginResponse,
  ErrorCode,
  LoginEntry,
  LoginKind,
  ManagedAccount,
  PasswordLinkInfo,
  Person,
} from "../src/generated/protocol";

export const secret = () => randomBytes(32).toString("hex");

/** Ends a request with this answer. */
export class Refusal extends Error {
  constructor(
    readonly code: ErrorCode,
    /** What the answer says besides. */
    readonly more: Pick<ApiError, "wait_seconds" | "email"> = {},
  ) {
    super(code);
  }
}

export type StoredAccount = Account & { disabled: boolean; password: string | null };

/**
 * Logging in again in the same browser changes the one that is there. So whoever is in a call under it, or waits to be
 * let in, goes on under the new one, as with the real server.
 */
export type Login = {
  token: string;
  id: string;
  account: StoredAccount;
  kind: LoginKind;
  label: string;
  created_at: number;
  last_used_at: number;
  ended: boolean;
};

/** Who asks to be logged in. */
export type Device = { label: string; login: Login | null };

/** Everything that a title or a name can be. */
export function text(value: unknown, longest: number): string {
  const result = typeof value === "string" ? value.trim() : "";
  if (!result || [...result].length > longest || /\p{Cc}/u.test(result)) throw new Refusal("invalid_request");
  return result;
}

const normalised = (password: string) => password.normalize("NFKC");

/** The form in which addresses are kept and compared. */
const address = (value: string) => value.trim().toLowerCase();

/** Refuses a password that the server would not take. Of its rules about easy ones only the simplest are here. */
export function requireGoodPassword(password: string, email: string, name: string) {
  const typed = normalised(password);
  const lengths = [password, typed].map((spelling) => [...spelling].length);
  if (lengths.some((length) => length < 15 || length > 128)) throw new Refusal("invalid_request");
  const own = [email, name].map((one) => normalised(one).toLowerCase());
  if (new Set(typed).size < 6 || own.includes(typed.toLowerCase())) throw new Refusal("weak_password");
}

/** After this many wrong passwords the next attempt has to wait. */
const attempts = 5;

export class Accounts {
  readonly all: StoredAccount[] = [];
  private readonly logins: Login[] = [];
  private readonly passwordLinks = new Map<string, StoredAccount>();
  private readonly codes = new Map<string, { challenge: string; login: Login }>();
  private readonly wrong = new Map<string, { count: number; until: number }>();

  constructor(private readonly now: () => number) {}

  /** Two accounts can have the same name, but not the same address. */
  add(email: string, display_name: string, more: Partial<StoredAccount> = {}): StoredAccount {
    if (this.withAddress(email)) throw new Refusal("address_taken");
    const account = {
      id: randomUUID(),
      email: address(email),
      display_name: text(display_name, 64),
      email_proven: false,
      is_admin: false,
      disabled: false,
      password: null,
      ...more,
    };
    this.all.push(account);
    return account;
  }

  find(id: string): StoredAccount | undefined {
    return this.all.find((account) => account.id === id);
  }

  withAddress(email: string): StoredAccount | undefined {
    return this.all.find((account) => account.email === address(email));
  }

  // Logins

  /** Null also for one that no longer works. */
  byToken(token: string | undefined): Login | null {
    const login = this.logins.find((login) => login.token === token);
    return login && !login.account.disabled ? login : null;
  }

  enter(account: StoredAccount, kind: LoginKind, { label, login }: Device): Login {
    const now = this.now();
    const entered = { token: secret(), id: randomUUID(), account, kind, label, created_at: now, last_used_at: now, ended: false };
    if (login) return Object.assign(login, entered);
    this.logins.push(entered);
    return entered;
  }

  private end(which: (login: Login) => boolean): number {
    const gone = this.logins.filter(which);
    for (const login of gone) {
      login.ended = true;
      this.logins.splice(this.logins.indexOf(login), 1);
    }
    return gone.length;
  }

  /** Everybody has to log in again. */
  endAll() {
    this.end(() => true);
  }

  checkPassword(email: string, password: string): StoredAccount {
    const key = address(email);
    const wrong = this.wrong.get(key) ?? { count: 0, until: 0 };
    if (this.now() < wrong.until) throw new Refusal("too_many_attempts");
    const account = this.all.find((account) => account.email === key && !account.disabled);
    if (account?.password && normalised(account.password) === normalised(password)) {
      this.wrong.delete(key);
      return account;
    }
    const count = wrong.count + 1;
    this.wrong.set(key, { count, until: count >= attempts ? this.now() + 60_000 : 0 });
    throw new Refusal("login_failed");
  }

  logIn(email: string, password: string, device: Device): Login {
    return this.enter(this.checkPassword(email, password), "browser", device);
  }

  logOut(login: Login) {
    this.end((other) => other === login);
  }

  list(mine: Login): LoginEntry[] {
    return this.logins
      .filter(({ account }) => account === mine.account)
      .sort((a, b) => b.last_used_at - a.last_used_at)
      .map((login) => {
        const { id, kind, label, created_at, last_used_at } = login;
        return { id, kind, label, created_at, last_used_at, current: login === mine };
      });
  }

  endOne({ account }: Login, id: string) {
    if (!this.end((login) => login.account === account && login.id === id)) throw new Refusal("not_found");
  }

  endOthers(mine: Login) {
    this.end((login) => login.account === mine.account && login !== mine);
  }

  // The own account

  rename({ account }: Login, display_name: string) {
    account.display_name = text(display_name, 64);
  }

  changePassword(login: Login, current: string, next: string) {
    const account = this.checkPassword(login.account.email, current);
    this.setPassword(account, next, { label: login.label, login });
  }

  /** This device is logged in with it, and every other one no longer. */
  setPassword(account: StoredAccount, password: string, device: Device): Login {
    requireGoodPassword(password, account.email, account.display_name);
    account.password = password;
    const login = this.enter(account, "browser", device);
    this.endOthers(login);
    this.endPasswordLinks(account);
    return login;
  }

  // Password links

  private endPasswordLinks(account: StoredAccount) {
    for (const [token, other] of this.passwordLinks) if (other === account) this.passwordLinks.delete(token);
  }

  /** The token of a new one, as whoever runs the server makes it there. It ends all other ways into the account. */
  passwordLink(account: StoredAccount): string {
    this.shutOut(account);
    const token = secret();
    this.passwordLinks.set(token, account);
    return token;
  }

  readPasswordLink(token: string): PasswordLinkInfo {
    const account = this.passwordLinks.get(token);
    if (!account) throw new Refusal("not_found");
    return { email: account.email, display_name: account.display_name };
  }

  usePasswordLink(token: string, password: string, device: Device): Login {
    const account = this.passwordLinks.get(token);
    if (!account) throw new Refusal("not_found");
    return this.setPassword(account, password, device);
  }

  /** Whoever was in it is out, and nothing that they know or have lets them in again. */
  shutOut(account: StoredAccount) {
    account.password = null;
    this.end((login) => login.account === account);
    this.endPasswordLinks(account);
  }

  // The desktop app

  approve(login: Login, challenge: string): string {
    if (!/^[0-9a-f]{64}$/.test(challenge)) throw new Refusal("invalid_request");
    const code = secret();
    this.codes.set(code, { challenge, login });
    return code;
  }

  logInApp(code: string, verifier: string): AppLoginResponse {
    const approved = this.codes.get(code);
    this.codes.delete(code);
    const isRight = approved?.challenge === createHash("sha256").update(verifier).digest("hex");
    if (!approved || !isRight || approved.login.ended) throw new Refusal("not_found");
    const login = this.enter(approved.login.account, "app", { label: "clowdermeet アプリ", login: null });
    return { login_token: login.token, account: account(login.account), mark: secret() };
  }
}

export const account = ({ id, email, display_name, email_proven, is_admin }: StoredAccount): Account => ({
  id,
  email,
  display_name,
  email_proven,
  is_admin,
});

export const managed = (stored: StoredAccount): ManagedAccount => ({
  ...account(stored),
  disabled: stored.disabled,
  has_password: stored.password !== null,
});

export const person = ({ id, display_name }: StoredAccount): Person => ({ id, display_name });

/** Fixed words, like those that the server chooses. */
export function label(userAgent = ""): string {
  const browser = /Edg/.test(userAgent) ? "Edge" : /Chrome\//.test(userAgent) ? "Chrome" : "ブラウザ";
  const system = /Windows/.test(userAgent) ? "Windows" : /Mac OS X/.test(userAgent) ? "macOS" : "Linux";
  return `${browser} / ${system}`;
}
