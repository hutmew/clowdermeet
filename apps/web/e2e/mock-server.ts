// Stands in for crates/server. The media side is real: tokens are signed for the local LiveKit, which is told about
// roles and about people who have to go, and the recording state is published in the room metadata, as the contract
// says. What the server does about accounts is in mock-accounts.ts and mock-registering.ts, and what it does about
// transcripts in mock-texts.ts.
import { createHmac, randomBytes, randomUUID } from "node:crypto";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { connect, createServer as createTcpServer, type Socket } from "node:net";
import type {
  AppLoginRequest,
  AppLoginTokenRequest,
  ChangePasswordRequest,
  CodeRequest,
  CorrectionRequest,
  CreateRoomRequest,
  EntryAnswer,
  EntryDecision,
  EntryRequest,
  EntryRequestForm,
  EntryRequestProof,
  ErrorCode,
  FinishNewEmailRequest,
  FinishPasswordResetRequest,
  FinishRegistrationRequest,
  GuestEntry,
  GuestEntrySetting,
  InviteInfo,
  InvitedAddress,
  InvitedPerson,
  InvitedSetting,
  JoinRequest,
  JoinResponse,
  KnownPerson,
  LoginOptions,
  LoginRequest,
  MakeTranscriptRequest,
  Meeting,
  NewEmailRequest,
  NewRegistrationLink,
  ParticipantAttributes,
  PasswordLinkRequest,
  PasswordResetRequest,
  ProofRequest,
  RecordingAccess,
  RecordingAccessSetting,
  RecordingFileKind,
  RecordingList,
  RecordingMode,
  RecordingState,
  RecordingSummary,
  RegisteringChange,
  RegistrationLinkRequest,
  RegistrationRequest,
  RejoinRequest,
  RemovalRequest,
  Role,
  RoomMetadata,
  SetPasswordRequest,
  SpeechChange,
  StartRecordingRequest,
  SummaryChange,
  TextOrder,
  TextServices,
  UpdateAccountRequest,
  UpdateOwnAccountRequest,
} from "../src/generated/protocol";
import { canRemove } from "../src/logic/roles";
// @ts-expect-error untyped script shared with the rest of the repository
import { signToken } from "../../../scripts/livekit-token.mjs";
import { account, Accounts, label, managed, person, Refusal, secret, text, type Login, type StoredAccount } from "./mock-accounts";
import { Registering } from "./mock-registering";
import { MockServices } from "./mock-services";
import { MockTexts } from "./mock-texts";
import { API_PORT, SIGNAL_PROXY_PORT, WEB_ORIGIN } from "./ports";

export const LIVEKIT_URL = process.env.LIVEKIT_URL ?? "";
if (!LIVEKIT_URL) throw new Error("run this with scripts/with-stack.sh");

type Room = {
  id: string;
  title: string;
  owner: StoredAccount;
  /** The last part of the one link. */
  invite: string;
  replaced: { by: StoredAccount; at: number } | null;
  guest_entry: GuestEntry;
  recording_access: RecordingAccess;
  invited: Invited[];
  requests: Asking[];
  members: Member[];
  created_at: number;
  last_used_at: number;
  /** How many the media server had last time. */
  people_inside: number;
  state: RecordingState;
  /** Since when, and which services stood on every screen then. Null while nothing is recorded. */
  announced: { at: number; services: TextServices | null } | null;
  /** What there is of them as text is in `MockServer.texts`. */
  recordings: Recorded[];
  files: Map<string, { type: string; body: Buffer }>;
};

type Recorded = Omit<RecordingSummary, "texts">;

/** An entry in the list of invited people. */
type Invited = {
  id: string;
  /** Null once somebody else has it. */
  email: string | null;
  /** Null as long as it waits for whoever proves the address. */
  account: StoredAccount | null;
  co_host: boolean;
  /** They have been in a meeting of this host, who knows their name since then. */
  has_come: boolean;
  /** Of two the one that was added later has the higher number. */
  place: number;
};

/** Somebody who has come in. */
type Member = {
  room: Room;
  participant: string;
  name: string;
  /** The one with which they came in, or came back. */
  login: Login | null;
  /** Null once it has ended. */
  session: string | null;
  /** When the media server last had them. */
  seen_at: number;
  /** Whether their client says to whom their voice may go. */
  names_services: boolean;
};

/** Somebody who has asked to come in. */
type Asking = {
  id: string;
  token: string;
  name: string;
  login: Login | null;
  state: "waiting" | "let_in" | "refused" | "taken_back";
  asked_at: number;
  seen_at: number;
  decided_at: number;
};

/** What a request says, and who sends it. */
type Question = {
  method: string;
  path: string[];
  query: URLSearchParams;
  body: unknown;
  /** Null also for one that no longer works. */
  login: Login | null;
  /** Of the cookie, whether it still works or not. */
  byCookie: boolean;
  member: Member | null;
  label: string;
};

/** 200 if nothing else is said, and 204 without a body. */
type Answer = { status?: number; body?: unknown; cookies?: string[] };

const statusOf: Record<ErrorCode, number> = {
  invalid_request: 400,
  key_of_another: 400,
  weak_password: 400,
  code_wrong: 400,
  unauthorized: 401,
  login_required: 401,
  login_failed: 401,
  forbidden: 403,
  must_ask: 403,
  entry_closed: 403,
  registering_closed: 403,
  link_needed: 403,
  address_not_allowed: 403,
  not_found: 404,
  address_unknown: 404,
  conflict: 409,
  waiting_full: 409,
  address_taken: 409,
  code_over: 410,
  too_many_attempts: 429,
  too_often: 429,
  internal: 500,
  unavailable: 503,
  mail_unavailable: 503,
  secret_unreadable: 503,
};

const second = 1000;
const minute = 60 * second;
const maxInvited = 100;
const maxCoHosts = 10;
/** How many can wait to be let in. */
const maxWaiting = 20;

const isHostOrCoHost = (role: Role) => role === "host" || role === "co_host";
const isHost = (role: Role) => role === "host";
const canSeeRecordings = (role: Role, room: Room) => isHostOrCoHost(role) || room.recording_access === "everyone";
const isActive = ({ state }: Room) => state.status !== "idle" && state.status !== "failed";

const isTooLong = (invited: { co_host: boolean }[]) =>
  invited.length > maxInvited || invited.filter(({ co_host }) => co_host).length > maxCoHosts;

/** The one that the login gives in this room. */
function roleOf(login: Login | null, room: Room): Role {
  if (!login || login.ended || login.account.disabled) return "guest";
  if (login.account === room.owner) return "host";
  // Somebody can be there twice, with the address from before and the one of now.
  const mine = room.invited.filter(({ account }) => account === login.account);
  if (mine.length === 0) return "guest";
  return mine.some(({ co_host }) => co_host) ? "co_host" : "invited";
}

/** As the host knows it. */
const nameFor = ({ has_come, account }: Invited) => (has_come && account ? account.display_name : null);

const entryFor = (role: Role, room: Room): GuestEntry => (role === "guest" ? room.guest_entry : "open");

function requireEntry(role: Role, room: Room, wasLetIn: boolean) {
  const entry = entryFor(role, room);
  if (entry === "closed") throw new Refusal("entry_closed");
  if (entry === "ask" && !wasLetIn) throw new Refusal("must_ask");
}

/** Like scripts/livekit-token.mjs, but with any claims. */
function sign(claims: object): string {
  const now = Math.floor(Date.now() / 1000);
  const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const payload = { iss: process.env.LIVEKIT_API_KEY, nbf: now - 10, exp: now + 600, ...claims };
  const body = `${encode({ alg: "HS256", typ: "JWT" })}.${encode(payload)}`;
  return `${body}.${createHmac("sha256", process.env.LIVEKIT_API_SECRET!).update(body).digest("base64url")}`;
}

/** Null if there is no such room, or nobody like that in it. */
async function livekit<T = unknown>(method: string, grant: object, body: object): Promise<T | null> {
  const token: string = signToken({ identity: "mock-server", video: grant });
  const response = await fetch(`${LIVEKIT_URL.replace(/^ws/, "http")}/twirp/livekit.RoomService/${method}`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`${method} failed: ${response.status} ${await response.text()}`);
  return (await response.json()) as T;
}

/** A minute of a quiet tone: something real to play, and to seek in. */
function wav(): Buffer {
  const rate = 8000;
  const data = Buffer.alloc(rate * 2 * 60);
  for (let i = 0; i < rate * 60; i++) data.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 440) / rate) * 2000), i * 2);
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(36 + data.length, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(1, 22);
  header.writeUInt32LE(rate, 24);
  header.writeUInt32LE(rate * 2, 28);
  header.writeUInt16LE(2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(data.length, 40);
  return Buffer.concat([header, data]);
}

const cookie = (name: string, value: string, seconds: number, path = "/") =>
  `clowdermeet-${name}=${value}; Path=${path}; HttpOnly; SameSite=Strict; Max-Age=${seconds}`;

export class MockServer {
  private rooms: Room[] = [];
  private readonly http = createServer((q, s) => void this.handle(q, s).catch((e) => this.fail(s, e)));
  private readonly sockets = new Set<Socket>();
  /** From each client to the media server. */
  private readonly ways = new Map<Socket, Socket>();
  private signalOpen = true;
  private readonly proxy = createTcpServer((client) => {
    if (!this.signalOpen) return void client.destroy();
    const upstream = connect(Number(new URL(LIVEKIT_URL).port), "127.0.0.1");
    for (const socket of [client, upstream]) {
      this.sockets.add(socket);
      socket.on("close", () => this.sockets.delete(socket));
      socket.on("error", () => socket.destroy());
    }
    client.on("close", () => {
      this.ways.delete(client);
      upstream.destroy();
    });
    upstream.on("close", () => client.destroy());
    client.pipe(upstream).pipe(client);
    this.ways.set(client, upstream);
  });
  private aheadMs = 0;
  private invitations = 0;
  private rounds: Promise<unknown> = Promise.resolve();
  private timer: NodeJS.Timeout | undefined;

  accounts!: Accounts;
  /** Who may register, the mails with their codes, and what can go wrong with both. */
  registering!: Registering;
  /** All transcripts and summaries, and what the services do about them. See `useServices`. */
  texts!: MockTexts;
  /** What people have set for the texts on the pages for that. */
  services!: MockServices;
  livekitUrl = LIVEKIT_URL;
  refuseRecording = false;
  /** A stop is then answered with `stopping`, and the video is added by `finishVideo`. */
  holdVideo = false;
  finishVideo: () => Promise<void> = async () => {};
  videoFile: Buffer = Buffer.alloc(0);
  lastRoomId = "";
  /** The next recording that is stopped is listed as one that broke off. */
  interruptNext = false;
  /** Every request for a file of a recording, with the Range header it had. `cookie` is one that still works. */
  fileRequests: { name: string; range: string | undefined; cookie: boolean }[] = [];
  /** Name of the account of everybody who has asked for a list of requests to come in, or null for a stranger. */
  requestListsAskedBy: (string | null)[] = [];

  constructor() {
    this.forgetAccounts();
    this.texts = new MockTexts(() => this.now());
  }

  private forgetAccounts() {
    this.accounts = new Accounts(() => this.now());
    this.registering = new Registering(this.accounts, () => this.now(), (account) => this.bindInvitations(account));
    this.services = new MockServices(() => this.texts.services);
  }

  /** As it is at the beginning of every test: nobody has an account, there are no meetings, and no service for texts. */
  async reset() {
    for (const room of this.rooms.splice(0)) await livekit("DeleteRoom", { roomCreate: true }, { room: room.id });
    this.forgetAccounts();
    this.texts = new MockTexts(() => this.now());
    this.aheadMs = 0;
    this.livekitUrl = LIVEKIT_URL;
    this.refuseRecording = false;
    this.holdVideo = false;
    this.interruptNext = false;
    this.fileRequests = [];
    this.requestListsAskedBy = [];
  }

  private now() {
    return Date.now() + this.aheadMs;
  }

  /** Its clock from now on. The media server's stays as it is, and pages have one of their own. */
  putForward(ms: number) {
    this.aheadMs += ms;
  }

  /** As 24 hours after everybody has come in. Whoever has no role from a login has to leave the call. */
  forgetSessions() {
    for (const room of this.rooms) for (const member of room.members) member.session = null;
    void this.keepRoles();
  }

  /** Every login ends, as after a month. */
  forgetLogins() {
    this.accounts.endAll();
    void this.keepRoles();
  }

  /** This server makes transcripts with these from now on, or none any more. Everybody in a call hears of it. */
  async useServices(services: TextServices | null) {
    this.texts.change(services);
    for (const room of this.rooms) await this.publish(room);
  }

  async start() {
    await this.listenApi();
    await new Promise<void>((done) => this.proxy.listen(SIGNAL_PROXY_PORT, "127.0.0.1", done));
    this.timer = setInterval(() => void this.keepRoles(), 2 * second);
  }

  async stop() {
    clearInterval(this.timer);
    await this.rounds;
    await this.closeApi();
    this.setSignal(false);
    this.proxy.close();
    await this.reset();
  }

  listenApi() {
    return new Promise<void>((done) => this.http.listen(API_PORT, "127.0.0.1", done));
  }

  closeApi() {
    this.http.closeAllConnections();
    return new Promise<void>((done) => this.http.close(() => done()));
  }

  /** Cuts or restores the signalling connection of clients that were given the proxy address. */
  setSignal(open: boolean) {
    this.signalOpen = open;
    if (!open) for (const socket of this.sockets) socket.destroy();
  }

  /** Holds back what those clients say to the media server. What it says still arrives. */
  holdSignal(held: boolean) {
    for (const [client, upstream] of this.ways) {
      if (held) client.unpipe(upstream);
      else client.pipe(upstream);
    }
  }

  /** Who is in the media room now, without the video jobs. */
  async participants(roomId: string) {
    const list = await livekit<{ participants?: { identity: string; name: string; attributes?: Record<string, string> }[] }>(
      "ListParticipants",
      { roomAdmin: true, room: roomId },
      { room: roomId },
    );
    return (list?.participants ?? []).map(({ identity, name, attributes }) => ({ identity, name, role: attributes?.role }));
  }

  /** The media server ends this connection, and nobody has asked for it. */
  async removeParticipant(roomId: string, name: string) {
    const identity = (await this.participants(roomId)).find((p) => p.name === name)?.identity;
    await livekit("RemoveParticipant", { roomAdmin: true, room: roomId }, { room: roomId, identity });
  }

  /** The video of the running recording fails and its audio goes on. */
  async loseVideo() {
    const room = this.lastRoom();
    if (room.state.status !== "recording") throw new Error("nothing is being recorded");
    await this.publish(room, { ...room.state, mode: "audio", video_started_at: null, video_lost: true });
  }

  /** Says something about the last room that no client understands. */
  async garble() {
    await livekit("UpdateRoomMetadata", { roomAdmin: true, room: this.lastRoomId }, { room: this.lastRoomId, metadata: "?" });
  }

  private lastRoom(): Room {
    return this.rooms.find(({ id }) => id === this.lastRoomId)!;
  }

  private metadata({ state, recording_access, guest_entry }: Room): string {
    const text_services = this.texts.services;
    return JSON.stringify({ recording: state, recording_access, guest_entry, text_services } satisfies RoomMetadata);
  }

  /** Tells everybody in the call. Nobody, if there is none. */
  private async publish(room: Room, state = room.state) {
    room.state = state;
    await livekit("UpdateRoomMetadata", { roomAdmin: true, room: room.id }, { room: room.id, metadata: this.metadata(room) });
  }

  /** The media server ends their connection, and takes none of the tokens that they still have. */
  private async turnAway(room: Room, members: Member[]) {
    const revoke_token_ts = Math.floor(Date.now() / 1000) + 1;
    for (const { participant: identity } of members) {
      const grant = { roomAdmin: true, room: room.id };
      await livekit("RemoveParticipant", grant, { room: room.id, identity, revoke_token_ts });
    }
  }

  /** Corrects what the media server shows next to people, and takes out whoever has no right to be there any more. */
  private keepRoles() {
    this.rounds = this.rounds.then(() => this.round()).catch((error) => console.error(error));
    return this.rounds;
  }

  private async round() {
    if (this.rooms.length === 0) return;
    const names = this.rooms.map(({ id }) => id);
    const { rooms = [] } = (await livekit<{ rooms?: { name: string }[] }>("ListRooms", { roomList: true }, { names }))!;
    for (const room of this.rooms) {
      room.people_inside = 0;
      if (!rooms.some(({ name }) => name === room.id)) continue;
      const people = await this.participants(room.id);
      for (const { identity, role: shown } of people) {
        const member = room.members.find(({ participant }) => participant === identity);
        // Whatever a test has brought in itself.
        if (!member) continue;
        room.people_inside++;
        member.seen_at = this.now();
        const role = roleOf(member.login, room);
        if (role === "guest" && !member.session) await this.turnAway(room, [member]);
        else if (role !== shown) {
          const attributes: ParticipantAttributes = { role };
          await livekit("UpdateParticipant", { roomAdmin: true, room: room.id }, { room: room.id, identity, attributes });
        }
      }
    }
  }

  private fail(response: ServerResponse, error: unknown) {
    const { code, more } = error instanceof Refusal ? error : new Refusal("internal");
    if (code === "internal") console.error(error);
    this.send(response, statusOf[code], { code, message: code, ...more });
  }

  private send(response: ServerResponse, status: number, body?: unknown) {
    response.writeHead(status, { "content-type": "application/json" });
    response.end(body === undefined ? undefined : JSON.stringify(body));
  }

  private async handle(request: IncomingMessage, response: ServerResponse) {
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk as Buffer);
    const { headers, method = "GET" } = request;
    // Another page of this computer could send the cookies along.
    if (method !== "GET" && (headers.origin ?? WEB_ORIGIN) !== WEB_ORIGIN) throw new Refusal("forbidden");

    const url = new URL(request.url ?? "/", "http://mock");
    const path = url.pathname.split("/").slice(2).map(decodeURIComponent);
    const cookies = new Map((headers.cookie ?? "").split("; ").map((pair) => pair.split("=") as [string, string]));
    const ofApp = headers["clowdermeet-login"];
    const login = this.accounts.byToken(ofApp === undefined ? cookies.get("clowdermeet-login") : String(ofApp));
    if (path[0] === "recordings") {
      const session = cookies.get(`clowdermeet-files-${this.roomOfFile(path[1]!)?.id}`);
      const member = this.memberWith(session);
      if (path[2] === "transcript.txt") return this.textFile(response, path[1]!, url.searchParams, login, member);
      return this.recordingFile(request, response, path, login, member);
    }

    const { status, body, cookies: set } = await this.answer({
      method,
      path,
      query: url.searchParams,
      body: chunks.length ? JSON.parse(Buffer.concat(chunks).toString()) : undefined,
      login,
      byCookie: ofApp === undefined,
      member: this.memberWith(headers.authorization?.replace("Bearer ", "")),
      label: label(headers["user-agent"]),
    });
    if (set) response.setHeader("set-cookie", set);
    this.send(response, status ?? (body === undefined ? 204 : 200), body);
  }

  private memberWith(session: string | undefined): Member | null {
    if (!session) return null;
    return this.rooms.flatMap(({ members }) => members).find((member) => member.session === session) ?? null;
  }

  private answer(question: Question): Answer | Promise<Answer> {
    switch (question.path[0]) {
      case "web-address":
        return { body: { origin: WEB_ORIGIN } };
      case "people":
        return { body: { people: this.invitedBefore(this.requireLogin(question).account) } };
      case "rooms":
        return this.aboutRooms(question);
      case "invites":
        return this.aboutInvites(question);
      default:
        return this.aboutAccounts(question);
    }
  }

  private requireLogin({ login }: Question): Login {
    if (!login) throw new Refusal("login_required");
    login.last_used_at = Math.max(login.last_used_at, this.now() - 5 * minute);
    return login;
  }

  // Accounts

  private aboutAccounts(question: Question): Answer {
    const { method, path, body, login, label } = question;
    const { accounts, registering } = this;
    const device = { label, login: question.byCookie ? login : null };
    /** Whoever has just logged in. */
    const welcome = (login: Login): Answer => {
      void this.keepRoles();
      const cookies = [cookie("login", login.token, 31 * 24 * 3600), cookie("browser", "known", 400 * 24 * 3600)];
      return { body: account(login.account), cookies };
    };

    switch (`${method} ${path.join("/")}`) {
      case "GET login":
        return { body: { ...registering.options(), texts: this.texts.areThere() } satisfies LoginOptions };
      case "POST registration-links/read":
        registering.readLink((body as RegistrationLinkRequest).link);
        return {};
      case "POST registrations":
        return { status: 202, body: registering.startRegistering(body as RegistrationRequest) };
      case "POST password-resets":
        return { status: 202, body: registering.startReset((body as PasswordResetRequest).email) };
      case "POST proofs/code": {
        const { proof, code } = body as CodeRequest;
        registering.checkCode(proof, code);
        return {};
      }
      case "POST proofs/mail":
        registering.sendAgain((body as ProofRequest).proof);
        return {};
      case "POST registrations/finish":
        return welcome(registering.finishRegistration(body as FinishRegistrationRequest, device));
      case "POST password-resets/finish":
        return welcome(registering.finishReset(body as FinishPasswordResetRequest, device));
      case "POST login": {
        const { email, password } = body as LoginRequest;
        const entered = accounts.logIn(email, password, device);
        registering.endResetsOf(entered.account);
        return welcome(entered);
      }
      case "POST logout":
        if (login) {
          accounts.logOut(login);
          registering.endResetsOf(login.account);
        }
        void this.keepRoles();
        return { cookies: [cookie("login", "", 0)] };
      case "POST password-links/read":
        return { body: accounts.readPasswordLink((body as PasswordLinkRequest).token) };
      case "POST password-links/use": {
        const { token, password } = body as SetPasswordRequest;
        const login = accounts.usePasswordLink(token, password, device);
        registering.passwordChanged(login.account);
        return welcome(login);
      }
      case "POST app-logins/token": {
        const { code, verifier } = body as AppLoginTokenRequest;
        return { body: accounts.logInApp(code, verifier) };
      }
    }

    const mine = this.requireLogin(question);
    switch (`${method} ${path.join("/")}`) {
      case "GET account":
        return { body: account(mine.account) };
      case "PUT account":
        accounts.rename(mine, (body as UpdateOwnAccountRequest).display_name);
        return { body: account(mine.account) };
      case "PUT account/password": {
        if (!question.byCookie) throw new Refusal("login_required");
        const { current, new: next } = body as ChangePasswordRequest;
        accounts.changePassword(mine, current, next);
        registering.passwordChanged(mine.account);
        return welcome(mine);
      }
      case "POST account/email":
        return { status: 202, body: registering.startNewEmail(mine.account, body as NewEmailRequest) };
      case "PUT account/email":
        registering.finishNewEmail(mine.account, body as FinishNewEmailRequest);
        void this.keepRoles();
        return { body: account(mine.account) };
      case "GET account/logins":
        return { body: { logins: accounts.list(mine) } };
      case "DELETE account/logins":
        accounts.endOthers(mine);
        void this.keepRoles();
        return {};
      case "GET account/text-services":
        return { body: this.services.settings(mine.account) };
      case "PUT account/text-services/speech":
      case "PUT account/text-services/summary":
        return this.changeServices(mine.account, mine.account, path[2]!, body);
      case "POST account/text-services/speech/test":
      case "POST account/text-services/summary/test":
        return { body: this.services.try(mine.account, path[2]) };
      case "POST app-logins":
        if (!question.byCookie) throw new Refusal("login_required");
        return { body: { code: accounts.approve(mine, (body as AppLoginRequest).challenge) } };
    }
    if (method === "DELETE" && path[0] === "account" && path[1] === "logins") {
      accounts.endOne(mine, path[2]!);
      void this.keepRoles();
      return {};
    }

    const forAdmins = ["accounts", "registering", "registration-links", "text-services"];
    if (!forAdmins.includes(path[0]!)) throw new Refusal("not_found");
    if (!mine.account.is_admin) throw new Refusal("forbidden");
    switch (`${method} ${path.join("/")}`) {
      case "GET accounts":
        return { body: { accounts: accounts.all.map(managed) } };
      case "GET registering":
        return { body: registering.settings() };
      case "PUT registering":
        registering.change(body as RegisteringChange);
        return { body: registering.settings() };
      case "GET registration-links":
        return { body: { links: registering.listLinks() } };
      case "POST registration-links":
        return { body: registering.makeLink(mine.account, (body as NewRegistrationLink).max_uses) };
      case "GET text-services":
        return { body: this.services.settings(null) };
      case "PUT text-services/speech":
      case "PUT text-services/summary":
        return this.changeServices(mine.account, null, path[1]!, body);
      case "POST text-services/speech/test":
      case "POST text-services/summary/test":
        return { body: this.services.try(null, path[1]) };
    }
    if (method === "DELETE" && path[0] === "registration-links") {
      registering.endLink(path[1]!);
      return {};
    }
    const chosen = accounts.find(path[1] ?? "");
    if (method !== "PUT" || !chosen) throw new Refusal("not_found");
    this.changeAccount(mine.account, chosen, body as UpdateAccountRequest);
    return { body: managed(chosen) };
  }

  /** By whoever knows the password of the own account. */
  private changeServices(by: StoredAccount, owner: StoredAccount | null, kind: string, body: unknown): Answer {
    const change = body as SpeechChange | SummaryChange;
    const checkPassword = () => void this.accounts.checkPassword(by.email, change.current_password);
    return { body: this.services.change(owner, kind as "speech" | "summary", change, checkPassword) };
  }

  /** By an administrator, and only what is there. */
  private changeAccount(by: StoredAccount, account: StoredAccount, change: UpdateAccountRequest) {
    const { disabled, is_admin, current_password } = change;
    if (account === by && (disabled || is_admin === false)) throw new Refusal("conflict");
    if (is_admin) {
      if (current_password === null) throw new Refusal("invalid_request");
      this.accounts.checkPassword(by.email, current_password);
    }
    Object.assign(account, {
      disabled: disabled ?? account.disabled,
      // Starting it again does not give the role back.
      is_admin: disabled ? false : (is_admin ?? account.is_admin),
    });
    if (disabled) {
      this.accounts.shutOut(account);
      this.services.forget(account);
      this.registering.endProofsOf(account);
    }
    if (disabled || is_admin === false) this.registering.endLinksOf(account);
    void this.keepRoles();
  }

  // Meetings

  /**
   * The room, if whoever asks has a role in it that may do this. A session makes somebody a guest and no more, and only
   * counts where the route takes one.
   */
  private require(question: Question, may: (role: Role, room: Room) => boolean, takesSession = false): Room {
    const { path, login } = question;
    const member = takesSession ? question.member : null;
    if (!takesSession) this.requireLogin(question);
    const room = this.rooms.find(({ id }) => id === path[1]);
    const role = room ? roleOf(login, room) : "guest";
    if (!room || (role === "guest" && member?.room !== room)) {
      throw new Refusal(login || member ? "forbidden" : "unauthorized");
    }
    if (!may(role, room)) throw new Refusal("forbidden");
    return room;
  }

  /** Those who wait and still have to, the first one first. */
  private waiting(room: Room): Asking[] {
    return room.requests.filter((asking) => this.isWaiting(asking) && roleOf(asking.login, room) === "guest");
  }

  private isWaiting({ state, seen_at, asked_at }: Asking): boolean {
    return state === "waiting" && seen_at > this.now() - 2 * minute && asked_at > this.now() - 60 * minute;
  }

  private meeting(room: Room, login: Login): Meeting {
    const role = roleOf(login, room);
    return {
      room_id: room.id,
      title: room.title,
      url: `${WEB_ORIGIN}/join/${room.invite}`,
      created_at: room.created_at,
      last_used_at: room.last_used_at,
      role,
      host: person(room.owner),
      recording_access: room.recording_access,
      texts: this.texts.areThere() || this.services.settings(room.owner).ready,
      people_inside: room.people_inside,
      control: isHostOrCoHost(role)
        ? {
            guest_entry: room.guest_entry,
            invited: room.invited.map((one): InvitedPerson => ({
              id: one.id,
              // Co-hosts have not typed it.
              email: role === "host" ? one.email : null,
              // Whoever asks always finds their own.
              display_name: one.account === login.account ? login.account.display_name : nameFor(one),
              co_host: one.co_host,
            })),
            link_replaced: room.replaced && { by: person(room.replaced.by), at: room.replaced.at },
            waiting: this.waiting(room).length,
          }
        : null,
    };
  }

  private async aboutRooms(question: Question): Promise<Answer> {
    const { method, path, query, body, login } = question;
    const [, id, what, which] = path;
    if (!id) {
      const mine = this.requireLogin(question);
      if (method === "POST") return { body: this.meeting(this.createRoom(mine.account, body as CreateRoomRequest), mine) };
      const count = Number(query.get("count") ?? 20);
      if (!(count >= 1 && count <= 500)) throw new Refusal("invalid_request");
      // Several can be made within one millisecond, and the newest is on top then too.
      const all = this.rooms
        .filter((room) => roleOf(mine, room) !== "guest")
        .reverse()
        .sort((a, b) => b.last_used_at - a.last_used_at || b.created_at - a.created_at);
      return { body: { meetings: all.slice(0, count).map((room) => this.meeting(room, mine)), more: all.length > count } };
    }

    if (what === "recordings" && which) return this.aboutTexts(question, which);
    switch (`${method} ${path.slice(2).join("/")}`) {
      case "POST rejoin":
        return this.comeBack(question);
      case "PUT recording": {
        const room = this.require(question, isHostOrCoHost, true);
        if (this.refuseRecording) throw new Refusal("forbidden");
        await this.startRecording(room, (body as StartRecordingRequest).mode);
        return { body: room.state };
      }
      case "DELETE recording": {
        const room = this.require(question, isHostOrCoHost, true);
        if (this.refuseRecording) throw new Refusal("forbidden");
        await this.stopRecording(room);
        return { body: room.state };
      }
      case "GET recordings": {
        const room = this.require(question, canSeeRecordings, true);
        const recordings = room.recordings.map((recording) => this.withTexts(recording, roleOf(login, room)));
        return { body: { recordings, text_services: this.texts.services } satisfies RecordingList };
      }
      case "GET requests":
        this.requestListsAskedBy.push(login && login.account.display_name);
        return { body: { requests: this.requests(this.require(question, isHostOrCoHost)) } };
      case "POST requests/answer": {
        const room = this.require(question, isHostOrCoHost);
        const { requests, let_in } = body as EntryDecision;
        for (const asking of this.waiting(room).filter(({ id }) => requests.includes(id))) {
          Object.assign(asking, { state: let_in ? "let_in" : "refused", decided_at: this.now() });
        }
        return { body: { requests: this.requests(room) } };
      }
      case "PUT recording-access": {
        const room = this.require(question, isHost);
        room.recording_access = (body as RecordingAccessSetting).recording_access;
        await this.publish(room);
        return { body };
      }
    }

    // All of the others answer with the meeting as it is then.
    let room: Room;
    switch (`${method} ${what}`) {
      case "GET undefined":
        room = this.require(question, () => true);
        break;
      case "PUT guest-entry":
        room = this.require(question, isHostOrCoHost);
        this.setGuestEntry(room, (body as GuestEntrySetting).guest_entry);
        await this.publish(room);
        break;
      case "POST invited": {
        room = this.require(question, isHost);
        const { email, co_host } = body as InvitedAddress;
        const address = this.registering.anyAddress(email);
        const known = room.invited.find((one) => one.email === address);
        if (!known) this.setInvited(room, [...room.invited, this.invite(room.owner, address, co_host)]);
        // Meanwhile somebody can have the address that has waited here. The mark stays.
        else if (!known.account) {
          const { account, has_come } = this.invite(room.owner, address, co_host);
          Object.assign(known, { account, has_come });
          void this.keepRoles();
        }
        break;
      }
      case "PUT invited":
      case "DELETE invited": {
        room = this.require(question, isHost);
        const chosen = room.invited.find(({ id }) => id === which);
        if (!chosen) throw new Refusal("not_found");
        const others = room.invited.filter((one) => one !== chosen);
        const { co_host } = (body ?? {}) as InvitedSetting;
        const changed = room.invited.map((one) => (one === chosen ? { ...one, co_host } : one));
        this.setInvited(room, method === "PUT" ? changed : others);
        break;
      }
      case "POST invite":
        room = this.require(question, isHostOrCoHost);
        await this.replaceInvite(room, login!.account);
        break;
      case "POST removals":
        room = this.require(question, isHostOrCoHost);
        await this.takeOut(room, roleOf(login, room), body as RemovalRequest);
        break;
      default:
        throw new Refusal("not_found");
    }
    return { body: this.meeting(room, login!) };
  }

  private createRoom(owner: StoredAccount, { title, invited, guest_entry, recording_access }: CreateRoomRequest): Room {
    const people = invited.map(({ email, co_host }) => ({ email: this.registering.anyAddress(email), co_host }));
    if (new Set(people.map(({ email }) => email)).size < people.length || isTooLong(people)) {
      throw new Refusal("invalid_request");
    }
    const now = this.now();
    const room: Room = {
      id: `web-e2e-${randomBytes(12).toString("base64url")}`,
      title: text(title, 200),
      owner,
      invite: secret(),
      replaced: null,
      guest_entry,
      recording_access,
      invited: people.map(({ email, co_host }) => this.invite(owner, email, co_host)),
      requests: [],
      members: [],
      created_at: now,
      last_used_at: now,
      people_inside: 0,
      state: { status: "idle" },
      announced: null,
      recordings: [],
      files: new Map(),
    };
    this.rooms.push(room);
    this.lastRoomId = room.id;
    return room;
  }

  // The invited people

  /** Every entry in the lists of this host, the last one first. */
  private invitedBy(host: StoredAccount): Invited[] {
    const all = this.rooms.filter(({ owner }) => owner === host).flatMap(({ invited }) => invited);
    return all.sort((a, b) => b.place - a.place);
  }

  /** Every address once, and only those that could be invited again. */
  private invitedBefore(host: StoredAccount): KnownPerson[] {
    const people = new Map<string, string | null>();
    for (const one of this.invitedBy(host)) {
      const canBe = one.account ? one.account !== host : this.registering.mail;
      if (one.email && canBe) people.set(one.email, people.get(one.email) ?? nameFor(one));
    }
    return [...people].map(([email, display_name]) => ({ email, display_name }));
  }

  /** An entry for a list of this host: for whoever has the address, or has had it when this host used it last. */
  private invite(host: StoredAccount, email: string, co_host: boolean): Invited {
    const before = this.invitedBy(host).filter((one) => one.email === email && one.account);
    const account = this.accounts.withAddress(email) ?? before[0]?.account ?? null;
    if (account === host) throw new Refusal("invalid_request");
    if (!account && !this.registering.mail) {
      this.registering.countUnknown(host);
      throw new Refusal("address_unknown", { email });
    }
    const has_come = before.some((one) => one.account === account && one.has_come);
    return { id: randomUUID(), email, account, co_host, has_come, place: this.invitations++ };
  }

  private setInvited(room: Room, invited: Invited[]) {
    if (isTooLong(invited)) throw new Refusal("conflict");
    room.invited = invited;
    void this.keepRoles();
  }

  /** This account has its address from now on. Only a proven one finds the invitations that have waited for it. */
  private bindInvitations(account: StoredAccount) {
    for (const one of this.rooms.flatMap(({ invited }) => invited)) {
      if (one.email !== account.email) continue;
      if (one.account && one.account !== account) one.email = null;
      else if (account.email_proven) one.account = account;
    }
  }

  /** Whoever comes in with a login tells the host their name. */
  private hasCome(room: Room, login: Login | null) {
    for (const one of this.invitedBy(room.owner)) if (login && one.account === login.account) one.has_come = true;
  }

  /** Those who wait come in, or have to do without. It touches nobody who is in the call. */
  private setGuestEntry(room: Room, guest_entry: GuestEntry) {
    room.guest_entry = guest_entry;
    if (guest_entry === "closed") room.requests = [];
    if (guest_entry !== "open") return;
    for (const asking of this.waiting(room)) Object.assign(asking, { state: "let_in", decided_at: this.now() });
  }

  /** What the old link gave ends too, but not for whoever is in the call. */
  private async replaceInvite(room: Room, by: StoredAccount) {
    const inside = new Set((await this.participants(room.id)).map(({ identity }) => identity));
    Object.assign(room, { invite: secret(), replaced: { by, at: this.now() }, requests: [] });
    const gone = room.members.filter(({ participant, session }) => session && !inside.has(participant));
    for (const member of gone) member.session = null;
    void this.turnAway(room, gone.filter(({ login }) => roleOf(login, room) === "guest"));
  }

  /** An invited person goes with all devices, and leaves the list. */
  private async takeOut(room: Room, askedBy: Role, { participant_id, guest_entry }: RemovalRequest) {
    const member = room.members.find(({ participant }) => participant === participant_id);
    if (!member) throw new Refusal("not_found");
    if (!canRemove(askedBy, roleOf(member.login, room))) throw new Refusal("forbidden");
    const account = member.login && !member.login.ended ? member.login.account : null;
    const isTheirs = (login: Login | null) => account !== null && login?.account === account;
    room.invited = room.invited.filter((one) => account === null || one.account !== account);
    room.requests = room.requests.filter(({ login }) => !isTheirs(login));
    const gone = room.members.filter((other) => other === member || isTheirs(other.login));
    for (const other of gone) other.session = null;
    void this.turnAway(room, gone);
    if (guest_entry) {
      this.setGuestEntry(room, guest_entry);
      await this.publish(room);
    }
  }

  // Coming in

  private async aboutInvites(question: Question): Promise<Answer> {
    const { method, path, body, login } = question;
    const room = this.rooms.find(({ invite }) => invite === path[1]);
    if (!room) throw new Refusal("not_found");
    const role = roleOf(login, room);
    switch (`${method} ${path.slice(2).join("/")}`) {
      case "GET ": {
        const entry = entryFor(role, room);
        const recording_active = entry === "open" ? isActive(room) : null;
        const logged_in_as = login && login.account.display_name;
        const text_services = this.texts.services;
        const body = { room_title: room.title, role, entry, recording_active, logged_in_as, text_services };
        return { body: body satisfies InviteInfo };
      }
      case "POST requests":
        return { body: { request: this.ask(room, role, login, body as EntryRequestForm) } };
      case "POST requests/check":
        return { body: this.check(room, role, login, body as EntryRequestProof) };
      case "POST requests/withdraw": {
        const asking = this.askingWith(room, (body as EntryRequestProof).request);
        if (asking && asking.state !== "refused") Object.assign(asking, { state: "taken_back", decided_at: this.now() });
        return {};
      }
      case "POST join":
        return this.join(room, role, login, body as JoinRequest);
    }
    throw new Refusal("not_found");
  }

  private askingWith(room: Room, token: string | null): Asking | undefined {
    return room.requests.find((asking) => asking.token === token);
  }

  private requests(room: Room): EntryRequest[] {
    return this.waiting(room).map(({ id, name, login, asked_at }) => ({
      id,
      display_name: name,
      account_name: login && !login.ended ? login.account.display_name : null,
      asked_at,
    }));
  }

  private ask(room: Room, role: Role, login: Login | null, { display_name }: EntryRequestForm): string {
    const name = text(display_name, 64);
    const entry = entryFor(role, room);
    if (entry === "open") throw new Refusal("conflict");
    if (entry === "closed") throw new Refusal("entry_closed");
    const now = this.now();
    const mine = room.requests.filter((asking) => login && asking.login === login && asking.state === "waiting");
    const keepsPlace = ({ state, decided_at }: Asking) =>
      (state === "refused" || state === "taken_back") && decided_at > now - minute;
    const taken = this.waiting(room).filter((asking) => !mine.includes(asking)).length;
    if (taken + mine.length + room.requests.filter(keepsPlace).length >= maxWaiting) throw new Refusal("waiting_full");
    for (const asking of mine) Object.assign(asking, { state: "taken_back", decided_at: now });
    const token = secret();
    room.requests.push({ id: randomUUID(), token, name, login, state: "waiting", asked_at: now, seen_at: now, decided_at: 0 });
    return token;
  }

  private check(room: Room, role: Role, login: Login | null, { request }: EntryRequestProof): EntryAnswer {
    const asking = this.askingWith(room, request);
    if (asking && this.isWaiting(asking)) Object.assign(asking, { seen_at: this.now(), login });
    const entry = entryFor(role, room);
    if (entry === "closed") return { status: "closed" };
    if (entry === "open" || (asking && this.wasLetIn(asking))) return { status: "let_in", recording_active: isActive(room) };
    if (asking?.state === "refused") return { status: "refused" };
    return { status: asking && this.isWaiting(asking) ? "waiting" : "ended" };
  }

  private wasLetIn({ state, decided_at }: Asking): boolean {
    return state === "let_in" && decided_at > this.now() - 10 * minute;
  }

  private async join(room: Room, role: Role, login: Login | null, asked: JoinRequest): Promise<Answer> {
    const { display_name, request, names_services } = asked;
    const typed = text(display_name, 64);
    const asking = this.askingWith(room, request);
    const letIn = asking && this.wasLetIn(asking) ? asking : null;
    requireEntry(role, room, letIn !== null);
    // Good for one time.
    room.requests = room.requests.filter((other) => other !== asking);
    const now = this.now();
    const session = secret();
    const [participant, name] = [`p-${randomUUID()}`, letIn?.name ?? typed];
    const member = { room, participant, name, login, session, seen_at: now, names_services };
    room.members.push(member);
    room.last_used_at = now;
    this.hasCome(room, login);
    return this.admit(member, session, login);
  }

  private async comeBack({ member, path, body, login }: Question): Promise<Answer> {
    if (!member?.session) throw new Refusal("unauthorized");
    const { room, seen_at, session } = member;
    if (room.id !== path[1]) throw new Refusal("forbidden");
    if (seen_at <= this.now() - 10 * minute) requireEntry(roleOf(login, room), room, false);
    member.login = login;
    member.names_services = (body as RejoinRequest | undefined)?.names_services ?? false;
    this.hasCome(room, login);
    void this.keepRoles();
    return this.admit(member, session, login);
  }

  /** Lets somebody into the media room, and leaves the session with the browser for the files. */
  private async admit({ room, participant, name }: Member, session: string, login: Login | null): Promise<Answer> {
    const { rooms = [] } = (await livekit<{ rooms?: object[] }>("ListRooms", { roomList: true }, { names: [room.id] }))!;
    // One that is there has its metadata, and maybe a test has changed it.
    if (rooms.length === 0) {
      await livekit("CreateRoom", { roomCreate: true }, { name: room.id, metadata: this.metadata(room) });
    }
    const role = roleOf(login, room);
    const livekit_token = sign({
      sub: participant,
      name,
      video: { roomJoin: true, room: room.id },
      attributes: { role } satisfies ParticipantAttributes,
    });
    const body: JoinResponse = {
      room_id: room.id,
      room_title: room.title,
      participant_id: participant,
      role,
      logged_in_as: login && login.account.display_name,
      session_token: session,
      livekit_url: this.livekitUrl,
      livekit_token,
      recording: room.state,
      recording_access: room.recording_access,
      guest_entry: room.guest_entry,
    };
    return { body, cookies: [cookie(`files-${room.id}`, session, 24 * 3600, "/api/recordings")] };
  }

  // Recordings

  private withTexts(recording: Recorded, role: Role): RecordingSummary {
    return { ...recording, texts: this.texts.of(recording.id, isHostOrCoHost(role)) };
  }

  /** The transcript and the summary of one recording. */
  private aboutTexts(question: Question, id: string): Answer {
    const { method, path, body, login } = question;
    const { texts } = this;
    const asked = `${method} ${path.slice(4).join("/")}`;
    const room = this.require(question, asked === "GET transcript" ? canSeeRecordings : isHostOrCoHost, true);
    const recording = room.recordings.find((one) => one.id === id);
    if (!recording) throw new Refusal("not_found");
    const role = roleOf(login, room);
    switch (asked) {
      case "GET transcript":
        return { body: texts.read(room, this.withTexts(recording, role), isHostOrCoHost(role)) };
      case "PUT transcript/lines":
        return { body: texts.correct(id, body as CorrectionRequest) };
      case "DELETE transcript/making":
        texts.stop(id);
        return {};
      case "DELETE transcript":
        texts.remove(id);
        return {};
      case "DELETE summary/making":
        texts.stopSummary(id);
        return {};
      case "DELETE summary":
        texts.removeSummary(id);
        return {};
      case "POST transcript":
        texts.make(room.id, id, body as MakeTranscriptRequest);
        break;
      case "POST transcript/retry":
        texts.again(id, body as TextOrder);
        break;
      case "POST summary":
        texts.makeSummary(id, body as TextOrder);
        break;
      default:
        throw new Refusal("not_found");
    }
    return { status: 202, body: texts.of(id, true) };
  }

  private roomOfFile(recording: string): Room | undefined {
    return this.rooms.find(({ recordings }) => recordings.some(({ id }) => id === recording));
  }

  private requireFiles(room: Room, login: Login | null, member: Member | null) {
    const role = roleOf(login, room);
    if (role === "guest" && member?.room !== room) throw new Refusal(login ? "forbidden" : "unauthorized");
    if (!canSeeRecordings(role, room)) throw new Refusal("forbidden");
  }

  /** The transcript for saving, by the cookies alone as well. */
  private textFile(response: ServerResponse, id: string, query: URLSearchParams, login: Login | null, member: Member | null) {
    const room = this.roomOfFile(id);
    if (!room) throw new Refusal("not_found");
    this.requireFiles(room, login, member);
    const offset = Number(query.get("utc_offset") ?? 0);
    if (!Number.isInteger(offset) || Math.abs(offset) > 840) throw new Refusal("invalid_request");
    const { name, text } = this.texts.file(room.title, room.recordings.find((one) => one.id === id)!, offset);
    response.writeHead(200, {
      "content-type": "text/plain; charset=utf-8",
      "content-disposition": `attachment; filename="${name}"`,
      "cache-control": "private, no-store",
    });
    response.end(text);
  }

  /** By the cookies alone, as a player or a download link asks, and in byte ranges. */
  private recordingFile(
    request: IncomingMessage,
    response: ServerResponse,
    [, recording, , name]: string[],
    login: Login | null,
    member: Member | null,
  ) {
    const range = request.headers.range;
    this.fileRequests.push({ name: name!, range, cookie: login !== null || member !== null });
    const room = this.roomOfFile(recording!);
    const file = room?.files.get(`${recording}/${name}`);
    if (!room || !file) throw new Refusal("not_found");
    this.requireFiles(room, login, member);
    const { type, body } = file;
    const [, from, to] = /^bytes=(\d+)-(\d*)$/.exec(range ?? "") ?? [];
    const headers = { "content-type": type, "accept-ranges": "bytes", "cache-control": "private, no-store" };
    if (from === undefined) {
      response.writeHead(200, { ...headers, "content-length": body.length });
      return void response.end(body);
    }
    const end = to ? Number(to) : body.length - 1;
    const part = body.subarray(Number(from), end + 1);
    const content = `bytes ${from}-${end}/${body.length}`;
    response.writeHead(206, { ...headers, "content-length": part.length, "content-range": content });
    response.end(part);
  }

  private async startRecording(room: Room, mode: RecordingMode) {
    if (room.state.status === "recording") {
      if (mode !== "video" || room.state.mode === "video") return;
      await this.publish(room, { ...room.state, mode: "video" });
    } else {
      room.announced = { at: this.now(), services: this.texts.services };
      await this.publish(room, { status: "starting" });
      const started_at = Date.now();
      await this.publish(room, { status: "recording", mode, started_at, video_started_at: null, video_lost: false });
    }
    if (mode === "video") {
      setTimeout(() => {
        if (room.state.status === "recording") void this.publish(room, { ...room.state, video_started_at: Date.now() });
      }, 1500);
    }
  }

  /** The services that everybody knew of who was there. Null if the client of one of them cannot show such a thing. */
  private async toldServices({ id, members, announced }: Room): Promise<TextServices | null> {
    const inside = new Set((await this.participants(id)).map(({ identity }) => identity));
    const wereThere = members.filter(({ participant, seen_at }) => inside.has(participant) || seen_at >= announced!.at);
    return wereThere.every(({ names_services }) => names_services) ? announced!.services : null;
  }

  private async stopRecording(room: Room) {
    if (room.state.status !== "recording") return;
    const { mode, started_at, video_lost } = room.state;
    const told = await this.toldServices(room);
    room.announced = null;
    await this.publish(room, { status: "stopping" });
    const id = `rec-${randomUUID()}`;
    // Listed with its audio first, like a recording whose video is still being written.
    const recording: Recorded = {
      id,
      video: mode === "video" ? "finishing" : video_lost ? "lost" : "none",
      started_at,
      ended_at: Date.now(),
      interrupted: this.interruptNext,
      files: [],
    };
    this.interruptNext = false;
    const add = (name: string, type: string, body: Buffer, kind: RecordingFileKind) => {
      room.files.set(`${id}/${name}`, { type, body });
      recording.files = recording.files.filter((file) => file.name !== name);
      recording.files.push({ name, size_bytes: body.length, kind });
    };
    const addManifest = (videos: string[]) =>
      add("manifest.json", "application/json", Buffer.from(JSON.stringify({ videos })), { type: "manifest" });
    add("host.wav", "audio/wav", wav(), { type: "participant_audio", participant_id: "p", display_name: "司会" });
    add("mixed.wav", "audio/wav", wav(), { type: "mixed_audio" });
    addManifest([]);
    room.recordings.push(recording);
    this.texts.add(id, [{ participant_id: "p", display_name: "司会" }], told);

    const finish = async () => {
      if (mode === "video") {
        recording.video = video_lost ? "lost" : "complete";
        // What there was before the video was lost, and what came after it was added again.
        const videos = video_lost ? ["composite-rescued.webm", "composite-2.webm"] : ["composite.webm"];
        for (const name of videos) add(name, "video/webm", this.videoFile, { type: "composite_video" });
        addManifest(videos);
      }
      await this.publish(room, video_lost ? { status: "failed", reason: "video_lost" } : { status: "idle" });
    };
    if (mode === "video" && this.holdVideo) this.finishVideo = finish;
    else await finish();
  }
}
