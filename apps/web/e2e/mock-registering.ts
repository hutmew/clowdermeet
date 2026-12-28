// Who registers at the mock server, has forgotten a password or takes another address, and the mails about it. None
// really goes out: they are in `mails`, with their codes. The rules are those of crates/server/src/registering.rs.
import { randomInt, randomUUID } from "node:crypto";
import type {
  FinishNewEmailRequest,
  FinishPasswordResetRequest,
  FinishRegistrationRequest,
  LoginOptions,
  NewEmailRequest,
  ProofStarted,
  RegisteringChange,
  RegisteringSettings,
  RegistrationLinkCreated,
  RegistrationLinkEntry,
  RegistrationRequest,
  WhoMayRegister,
} from "../src/generated/protocol";
import { codeIn } from "../src/logic/proof";
import {
  Refusal,
  person,
  requireGoodPassword,
  secret,
  text,
  type Accounts,
  type Device,
  type Login,
  type StoredAccount,
} from "./mock-accounts";
import { WEB_ORIGIN } from "./ports";

export type Mail = {
  to: string;
  about:
    | "register"
    | "account-exists"
    | "reset"
    | "reset-not-by-mail"
    | "account-stopped"
    | "new-email"
    | "email-changed"
    | "password-changed";
  /** Eight digits, if it has any. */
  code: string | null;
};

type Proof = {
  token: string;
  purpose: "register" | "reset" | "change";
  email: string;
  /** Whose password or address it is about. */
  account: StoredAccount | null;
  link: Link | null;
  needs_code: boolean;
  /** Null if the mail has none. Then no code is right. */
  code: string | null;
  tries: number;
  proven: boolean;
  begun_at: number;
  over_at: number;
};

type Link = Omit<RegistrationLinkEntry, "made_by" | "ending"> & { token: string; made_by: StoredAccount };

const minute = 60_000;
const hour = 60 * minute;
const day = 24 * hour;
/** So many within so long. */
type Limit = [most: number, within: number];
const mailLimits: Limit[] = [[1, minute], [5, hour], [10, day]];

// As in crates/protocol/src/registering.rs.
const maxLinks = 50;
const maxDomains = 20;
const triesForACode = 5;

const isDomain = (domain: string) => /^[^\s@/:?#.]+(\.[^\s@/:?#.]+)+$/.test(domain) && !/^[\d.]+$/.test(domain);

export class Registering {
  who: WhoMayRegister = "link";
  domains: string[] = [];
  /** Whether this server sends mail at all. */
  mail = true;
  /** It does, but the mail server does not answer now. */
  mailAway = false;
  contact: string | null = null;
  /** In seconds: every start is refused with this wait. Null: only those that are too many by the rules. */
  tooOften: number | null = null;
  /** The server has too much to do to take another password. */
  busy = false;
  /** All that have gone out, the last one at the end. */
  readonly mails: Mail[] = [];
  private links: Link[] = [];
  private proofs: Proof[] = [];
  private readonly counted = new Map<string, number[]>();

  constructor(
    private readonly accounts: Accounts,
    private readonly now: () => number,
    /** An account has this address from now on. Invitations may have waited for it. */
    private readonly hasAddress: (account: StoredAccount) => void,
  ) {}

  /** The one in the last mail to this address, for whoever has the mailbox. */
  codeFor(email: string): string {
    const code = this.mails.findLast((mail) => mail.to === email)?.code;
    if (!code) throw new Error(`the last mail to ${email} has no code`);
    return code;
  }

  /** Whether there are transcripts is not known here. */
  options(): Omit<LoginOptions, "texts"> {
    const isFree = this.mail && (this.who === "domains" || this.who === "anybody");
    const registering = this.who === "nobody" ? "closed" : isFree ? "free" : "link";
    return { registering, mail: this.mail, contact: this.contact };
  }

  /** The form in which this one is kept. Refuses what no mail could reach. */
  address(typed: string): string {
    const email = this.anyAddress(typed);
    const [local, domain] = email.split("@") as [string, string];
    if (local.includes("..") || !isDomain(domain) || (this.mail && !/^[\x21-\x7e]+$/.test(local))) {
      throw new Refusal("invalid_request");
    }
    return email;
  }

  /** The same for one that somebody from before may have. Only what is no address at all is refused. */
  anyAddress(typed: string): string {
    const email = typed.trim().toLowerCase();
    if (!/^[^\s@]+@[^\s@]+$/.test(email) || email.length > 254) throw new Refusal("invalid_request");
    return email;
  }

  // The setting

  settings(): RegisteringSettings {
    return { who: this.who, domains: this.domains, mail: this.mail };
  }

  change({ who, domains }: RegisteringChange) {
    const kept = [...new Set(domains.map((domain) => domain.trim().toLowerCase()))];
    const isTooMany = kept.length > maxDomains || (who === "domains" && kept.length === 0);
    const needsMail = who === "domains" || who === "anybody";
    if (!kept.every(isDomain) || isTooMany || (needsMail && !this.mail)) throw new Refusal("invalid_request");
    Object.assign(this, { who, domains: kept });
  }

  /** The link that somebody uses up by registering with this address, out of the one that they have. */
  private usesUp<T>(email: string, link: T | null): T | null {
    if (this.who === "nobody") throw new Refusal("registering_closed");
    const isKnown = this.who === "domains" && this.domains.includes(email.split("@")[1]!);
    if (this.mail && (this.who === "anybody" || isKnown)) return null;
    if (link) return link;
    throw new Refusal(this.mail && this.who === "domains" ? "address_not_allowed" : "link_needed");
  }

  // Links

  private works = ({ uses, max_uses, expires_at }: Link) => uses < max_uses && expires_at > this.now();

  private entry({ token, made_by, ...link }: Link): RegistrationLinkEntry {
    return { ...link, made_by: person(made_by), ending: token.slice(-4) };
  }

  /** Those that work, the newest first. */
  listLinks(): RegistrationLinkEntry[] {
    return this.links.filter(this.works).map((link) => this.entry(link)).reverse();
  }

  makeLink(made_by: StoredAccount, max_uses: number): RegistrationLinkCreated {
    if (![1, 10, 100].includes(max_uses)) throw new Refusal("invalid_request");
    if (this.listLinks().length >= maxLinks) throw new Refusal("conflict");
    const [token, created_at] = [secret(), this.now()];
    const link = { token, id: randomUUID(), made_by, created_at, expires_at: created_at + 7 * day, max_uses, uses: 0 };
    this.links.push(link);
    return { link: this.entry(link), url: `${WEB_ORIGIN}/register#${token}` };
  }

  endLink(id: string) {
    this.links = this.links.filter((link) => link.id !== id);
  }

  /** Whoever has made them is no administrator any more, or has a new password. */
  endLinksOf(account: StoredAccount) {
    this.links = this.links.filter(({ made_by }) => made_by !== account);
  }

  readLink(token: string): Link {
    if (this.who === "nobody") throw new Refusal("registering_closed");
    const link = this.links.find((link) => link.token === token);
    if (!link || !this.works(link)) throw new Refusal("not_found");
    return link;
  }

  // Limits

  /** Counts this once more, unless one of these is full. `limits` are by the names of what is counted. */
  private count(limits: Record<string, Limit[]>) {
    const now = this.now();
    const waits = Object.entries(limits).flatMap(([name, list]) =>
      list.map(([most, within]) => (this.counted.get(name)?.at(-most) ?? -Infinity) + within - now),
    );
    const wait = this.tooOften === null ? Math.max(...waits) : this.tooOften * 1000;
    if (wait > 0) throw new Refusal("too_often", { wait_seconds: Math.ceil(wait / 1000) });
    for (const name of Object.keys(limits)) this.counted.set(name, [...(this.counted.get(name) ?? []), now]);
  }

  private countMail({ purpose, email, link, account }: Pick<Proof, "purpose" | "email" | "link" | "account">) {
    this.count({
      ...(this.mail && { [`${purpose} ${email} ${link?.id}`]: mailLimits }),
      ...(link && { [link.id]: [[Math.max(10, 5 * link.max_uses), day]] }),
      ...(purpose === "change" && { [account!.id]: [[10, day]] }),
    });
  }

  /** Before somebody learns that nobody here has an address. Only on a server without mail. */
  countUnknown({ id }: StoredAccount) {
    this.count({ [`inviting ${id}`]: [[30, hour]] });
  }

  // Proofs

  /** What the mail for this address says. Nothing else tells whether it has an account. */
  private write({ purpose, email, account }: Proof): Mail["about"] | null {
    const owner = this.accounts.withAddress(email);
    if (purpose === "register") return owner ? "account-exists" : "register";
    if (purpose === "change") return owner && owner !== account ? "account-exists" : "new-email";
    if (!owner) return null;
    if (owner.disabled) return "account-stopped";
    return owner.email_proven ? "reset" : "reset-not-by-mail";
  }

  private send(proof: Proof) {
    const about = this.write(proof);
    const hasCode = about === "register" || about === "reset" || about === "new-email";
    const now = this.now();
    if (proof.purpose === "reset") proof.account = this.accounts.withAddress(proof.email) ?? null;
    proof.code = hasCode ? String(randomInt(100_000_000)).padStart(8, "0") : null;
    proof.tries = 0;
    proof.over_at = Math.min(now + 30 * minute, proof.begun_at + 3 * hour);
    if (about) this.mails.push({ to: proof.email, about, code: proof.code });
  }

  private requireMail() {
    if (!this.mail || this.mailAway) throw new Refusal("mail_unavailable");
  }

  private begin(about: Pick<Proof, "purpose" | "email" | "link" | "account">): ProofStarted {
    if (this.mail) this.requireMail();
    this.countMail(about);
    const now = this.now();
    const proof: Proof = {
      ...about,
      token: secret(),
      needs_code: this.mail,
      code: null,
      tries: 0,
      proven: false,
      begun_at: now,
      over_at: now + 30 * minute,
    };
    this.proofs.push(proof);
    if (proof.needs_code) this.send(proof);
    return { proof: proof.token, needs_code: proof.needs_code };
  }

  private proof(token: string, ...purposes: Proof["purpose"][]): Proof {
    const proof = this.proofs.find((proof) => proof.token === token && proof.over_at > this.now());
    if (!proof || !purposes.includes(proof.purpose)) throw new Refusal("not_found");
    return proof;
  }

  private end(proof: Proof) {
    this.proofs = this.proofs.filter((other) => other !== proof);
  }

  endProofsOf(account: StoredAccount) {
    this.endResetsOf(account);
    this.proofs = this.proofs.filter((proof) => proof.account !== account);
  }

  /** They stay, as proofs of an address without an account, so that whoever has begun one sees nothing of it. */
  endResetsOf(account: StoredAccount) {
    for (const proof of this.proofs) {
      if (proof.account === account && proof.purpose === "reset") {
        Object.assign(proof, { account: null, code: null, proven: false });
      }
    }
  }

  startRegistering({ email: typed, link: token }: RegistrationRequest): ProofStarted {
    const email = this.address(typed);
    this.usesUp(email, token);
    const link = token === null ? null : this.readLink(token);
    return this.begin({ purpose: "register", email, link, account: null });
  }

  startReset(typed: string): ProofStarted {
    const email = this.address(typed);
    this.requireMail();
    return this.begin({ purpose: "reset", email, link: null, account: null });
  }

  startNewEmail(account: StoredAccount, { email: typed, current_password }: NewEmailRequest): ProofStarted {
    const email = this.address(typed);
    if (email !== account.email || !this.mail) {
      if (current_password === null) throw new Refusal("invalid_request");
      this.accounts.checkPassword(account.email, current_password);
    }
    return this.begin({ purpose: "change", email, link: null, account });
  }

  private tryCode(proof: Proof, typed: string) {
    if (!proof.needs_code) throw new Refusal("not_found");
    const isRight = proof.code !== null && codeIn(typed) === proof.code;
    if (!proof.proven) {
      if (proof.tries >= triesForACode) throw new Refusal("code_over");
      proof.tries++;
    }
    if (!isRight) throw new Refusal(!proof.proven && proof.tries >= triesForACode ? "code_over" : "code_wrong");
    if (!proof.proven) proof.over_at = Math.min(this.now() + 30 * minute, proof.begun_at + 3 * hour);
    proof.proven = true;
  }

  checkCode(token: string, code: string) {
    this.tryCode(this.proof(token, "register", "reset"), code);
  }

  sendAgain(token: string) {
    const proof = this.proof(token, "register", "reset", "change");
    if (!proof.needs_code) throw new Refusal("not_found");
    if (proof.proven) throw new Refusal("conflict");
    this.requireMail();
    this.countMail(proof);
    this.send(proof);
  }

  // The last steps

  private requireTime() {
    if (this.busy) throw new Refusal("too_many_attempts");
  }

  finishRegistration({ proof: token, display_name, password }: FinishRegistrationRequest, device: Device): Login {
    const proof = this.proof(token, "register");
    if (proof.needs_code && !proof.proven) throw new Refusal("not_found");
    const { email, needs_code } = proof;
    // One that was taken back is as if there had been none.
    const link = this.usesUp(email, this.links.find((link) => link === proof.link) ?? null);
    if (link && !this.works(link)) throw new Refusal("link_needed");
    if (this.accounts.withAddress(email)) throw new Refusal("address_taken");
    const name = text(display_name, 64);
    requireGoodPassword(password, email, name);
    this.requireTime();
    if (link) link.uses++;
    this.end(proof);
    const account = this.accounts.add(email, name, { email_proven: needs_code });
    this.hasAddress(account);
    return this.accounts.setPassword(account, password, device);
  }

  finishReset({ proof: token, password }: FinishPasswordResetRequest, device: Device): Login {
    const proof = this.proof(token, "reset");
    const { account, email } = proof;
    const isStill = account?.email === email && account.email_proven && !account.disabled;
    if (!proof.proven || !account || !isStill) throw new Refusal("not_found");
    requireGoodPassword(password, email, account.display_name);
    this.requireTime();
    const login = this.accounts.setPassword(account, password, device);
    this.passwordChanged(account);
    return login;
  }

  finishNewEmail(account: StoredAccount, { proof: token, code }: FinishNewEmailRequest) {
    const proof = this.proof(token, "change");
    if (proof.account !== account) throw new Refusal("not_found");
    const { email, needs_code } = proof;
    if (needs_code) {
      if (code === null) throw new Refusal("invalid_request");
      this.tryCode(proof, code);
    }
    const owner = this.accounts.withAddress(email);
    if (owner && owner !== account) throw new Refusal("address_taken");
    const before = account.email;
    this.endProofsOf(account);
    Object.assign(account, { email, email_proven: needs_code });
    if (before !== email) this.tell(before, "email-changed");
    this.hasAddress(account);
  }

  /** By a proof, by the password before, or by a password link. */
  passwordChanged(account: StoredAccount) {
    this.endProofsOf(account);
    this.endLinksOf(account);
    this.tell(account.email, "password-changed");
  }

  private tell(to: string, about: Mail["about"]) {
    if (this.mail) this.mails.push({ to, about, code: null });
  }
}
