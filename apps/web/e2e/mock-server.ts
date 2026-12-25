// Stands in for crates/server. The media side is real: tokens are signed for the local LiveKit and
// the recording state is published in the room metadata, as the contract says.
import { createHmac, randomBytes } from "node:crypto";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { connect, createServer as createTcpServer, type Socket } from "node:net";
import type {
  CreateRoomRequest,
  ErrorCode,
  JoinRequest,
  JoinResponse,
  ParticipantAttributes,
  RecordingAccess,
  RecordingAccessSetting,
  RecordingFileKind,
  RecordingMode,
  RecordingState,
  RecordingSummary,
  Role,
  RoomMetadata,
} from "../src/generated/protocol";
// @ts-expect-error untyped script shared with the rest of the repository
import { signToken } from "../../../scripts/livekit-token.mjs";
import { API_PORT, SIGNAL_PROXY_PORT, WEB_ORIGIN } from "./ports";

export const LIVEKIT_URL = process.env.LIVEKIT_URL ?? "";
if (!LIVEKIT_URL) throw new Error("run this with scripts/with-stack.sh");

type Room = {
  id: string;
  title: string;
  recording_access: RecordingAccess;
  state: RecordingState;
  recordings: RecordingSummary[];
  files: Map<string, { type: string; body: Buffer }>;
};

type Member = { room: Room; role: Role; participant: string; name: string };

const canSeeRecordings = ({ room, role }: Member) => role !== "guest" || room.recording_access === "everyone";

const secret = () => randomBytes(18).toString("base64url");

/** Like scripts/livekit-token.mjs, but with any claims. */
function sign(claims: object): string {
  const now = Math.floor(Date.now() / 1000);
  const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const payload = { iss: process.env.LIVEKIT_API_KEY, nbf: now - 10, exp: now + 600, ...claims };
  const body = `${encode({ alg: "HS256", typ: "JWT" })}.${encode(payload)}`;
  return `${body}.${createHmac("sha256", process.env.LIVEKIT_API_SECRET!).update(body).digest("base64url")}`;
}

async function livekit(method: string, grant: object, body: object): Promise<unknown> {
  const token: string = signToken({ identity: "mock-server", video: grant });
  const response = await fetch(`${LIVEKIT_URL.replace(/^ws/, "http")}/twirp/livekit.RoomService/${method}`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`${method} failed: ${response.status} ${await response.text()}`);
  return response.json();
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

export class MockServer {
  private readonly rooms = new Map<string, Room>();
  private readonly invites = new Map<string, { room: Room; role: Role }>();
  private readonly sessions = new Map<string, Member>();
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

  livekitUrl = LIVEKIT_URL;
  refuseRecording = false;
  /** A stop is then answered with `stopping`, and the video is added by `finishVideo`. */
  holdVideo = false;
  finishVideo: () => Promise<void> = async () => {};
  videoFile: Buffer = Buffer.alloc(0);
  lastRoomId = "";
  /** The next recording that is stopped is listed as one that broke off. */
  interruptNext = false;
  /** Every request for a file of a recording, with the Range header it had. */
  fileRequests: { name: string; range: string | undefined; cookie: boolean }[] = [];

  /** As after twelve hours. */
  forgetSessions() {
    this.sessions.clear();
  }

  async start() {
    await this.listenApi();
    await new Promise<void>((done) => this.proxy.listen(SIGNAL_PROXY_PORT, "127.0.0.1", done));
  }

  async stop() {
    await this.closeApi();
    this.setSignal(false);
    this.proxy.close();
    for (const room of this.rooms.values()) {
      await livekit("DeleteRoom", { roomCreate: true }, { room: room.id }).catch(() => {});
    }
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
    const admin = { roomAdmin: true, room: roomId };
    const list = (await livekit("ListParticipants", admin, { room: roomId })) as {
      participants?: { identity: string; name: string }[];
    };
    return (list.participants ?? []).map(({ identity, name }) => ({ identity, name }));
  }

  async removeParticipant(roomId: string, name: string) {
    const identity = (await this.participants(roomId)).find((p) => p.name === name)?.identity;
    await livekit("RemoveParticipant", { roomAdmin: true, room: roomId }, { room: roomId, identity });
  }

  /** The video of the running recording fails and its audio goes on. */
  async loseVideo() {
    const room = this.rooms.get(this.lastRoomId)!;
    if (room.state.status !== "recording") throw new Error("nothing is being recorded");
    await this.publish(room, { ...room.state, mode: "audio", video_started_at: null, video_lost: true });
  }

  /** Says something about the last room that no client understands. */
  async garble() {
    await livekit("UpdateRoomMetadata", { roomAdmin: true, room: this.lastRoomId }, { room: this.lastRoomId, metadata: "?" });
  }

  private async publish(room: Room, state: RecordingState) {
    room.state = state;
    const metadata: RoomMetadata = { recording: state, recording_access: room.recording_access };
    await livekit(
      "UpdateRoomMetadata",
      { roomAdmin: true, room: room.id },
      { room: room.id, metadata: JSON.stringify(metadata) },
    );
  }

  private fail(response: ServerResponse, error: unknown) {
    console.error(error);
    this.error(response, 500, "internal");
  }

  private send(response: ServerResponse, status: number, body: unknown) {
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(body));
  }

  private error(response: ServerResponse, status: number, code: ErrorCode) {
    this.send(response, status, { code, message: code });
  }

  private async handle(request: IncomingMessage, response: ServerResponse) {
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk as Buffer);
    const body = chunks.length ? JSON.parse(Buffer.concat(chunks).toString()) : undefined;
    const path = new URL(request.url ?? "/", "http://mock").pathname.split("/").slice(2).map(decodeURIComponent);
    const token = request.headers.authorization?.replace("Bearer ", "") ?? "";
    const session = this.sessions.get(token);

    if (request.method === "POST" && path.join() === "rooms") {
      return this.createRoom(response, body as CreateRoomRequest);
    }

    if (path[0] === "invites") {
      const invite = this.invites.get(path[1]!);
      if (!invite) return this.error(response, 404, "not_found");
      const { room, role } = invite;
      if (request.method === "GET") {
        const recording_active = !["idle", "failed"].includes(room.state.status);
        return this.send(response, 200, { room_title: room.title, role, recording_active });
      }
      const name = (body as JoinRequest).display_name;
      const participant = `p-${secret()}`;
      const sessionToken = secret();
      const member = { room, role, participant, name };
      this.sessions.set(sessionToken, member);
      return this.admit(response, sessionToken, member);
    }

    if (path[0] === "recordings") return this.recordingFile(request, response, `${path[1]}/${path[3]}`);

    if (!session) return this.error(response, 401, "unauthorized");

    if (path[0] === "rooms" && path[2] === "rejoin") return this.admit(response, token, session);
    if (path[0] === "rooms" && path[2] === "guest-invites") {
      if (session.role === "guest") return this.error(response, 403, "forbidden");
      return this.send(response, 200, this.newInvite(session.room, "guest"));
    }
    if (path[0] === "rooms" && path[2] === "recording-access") {
      if (session.role !== "host") return this.error(response, 403, "forbidden");
      session.room.recording_access = (body as RecordingAccessSetting).recording_access;
      await this.publish(session.room, session.room.state);
      return this.send(response, 200, body);
    }
    if (path[0] === "rooms" && path[2] === "recording") {
      if (session.role === "guest" || this.refuseRecording) return this.error(response, 403, "forbidden");
      if (request.method === "PUT") await this.startRecording(session.room, (body as { mode: RecordingMode }).mode);
      else await this.stopRecording(session.room);
      return this.send(response, 200, session.room.state);
    }
    if (path[0] === "rooms" && path[2] === "recordings") {
      if (!canSeeRecordings(session)) return this.error(response, 403, "forbidden");
      return this.send(response, 200, { recordings: session.room.recordings });
    }
    this.error(response, 404, "not_found");
  }

  /** Lets somebody into the media room, and leaves the session with the browser for the files. */
  private async admit(response: ServerResponse, sessionToken: string, { room, role, participant, name }: Member) {
    await livekit("CreateRoom", { roomCreate: true }, { name: room.id });
    const livekit_token = sign({
      sub: participant,
      name,
      video: { roomJoin: true, room: room.id },
      attributes: { role } satisfies ParticipantAttributes,
    });
    response.setHeader(
      "set-cookie",
      `clowdermeet-${room.id}-${role}=${sessionToken}; Path=/api/recordings; HttpOnly; SameSite=Strict`,
    );
    this.send(response, 200, {
      room_id: room.id,
      room_title: room.title,
      participant_id: participant,
      role,
      session_token: sessionToken,
      livekit_url: this.livekitUrl,
      livekit_token,
      recording: room.state,
      recording_access: room.recording_access,
    } satisfies JoinResponse);
  }

  /** By the cookie alone, as a player or a download link asks, and in byte ranges. */
  private recordingFile(request: IncomingMessage, response: ServerResponse, key: string) {
    const members = [...(request.headers.cookie ?? "").matchAll(/clowdermeet-[^=]+=([^;]+)/g)].flatMap(
      ([, token]) => this.sessions.get(token!) ?? [],
    );
    const range = request.headers.range;
    this.fileRequests.push({ name: key.split("/")[1]!, range, cookie: members.length > 0 });
    const mine = members.filter(({ room }) => room.files.has(key));
    if (mine.length === 0) return this.error(response, 401, "unauthorized");
    const member = mine.find(canSeeRecordings);
    if (!member) return this.error(response, 403, "forbidden");
    const { type, body } = member.room.files.get(key)!;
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

  private createRoom(response: ServerResponse, body: CreateRoomRequest) {
    const room: Room = {
      id: `web-e2e-${secret()}`,
      title: body.title,
      recording_access: body.recording_access,
      state: { status: "idle" },
      recordings: [],
      files: new Map(),
    };
    this.rooms.set(room.id, room);
    this.lastRoomId = room.id;
    const invite = (role: Role) => this.newInvite(room, role);
    this.send(response, 200, {
      room_id: room.id,
      invites: {
        host: { name: body.host_name, ...invite("host") },
        co_hosts: body.co_host_names.map((name) => ({ name, ...invite("co_host") })),
        guest: invite("guest"),
      },
    });
  }

  private newInvite(room: Room, role: Role) {
    const token = secret();
    this.invites.set(token, { room, role });
    return { token, url: `${WEB_ORIGIN}/join/${token}` };
  }

  private async startRecording(room: Room, mode: RecordingMode) {
    if (room.state.status === "recording") {
      if (mode !== "video" || room.state.mode === "video") return;
      await this.publish(room, { ...room.state, mode: "video" });
    } else {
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

  private async stopRecording(room: Room) {
    if (room.state.status !== "recording") return;
    const { mode, started_at, video_lost } = room.state;
    await this.publish(room, { status: "stopping" });
    const id = `rec-${secret()}`;
    // Listed with its audio first, like a recording whose video is still being written.
    const recording: RecordingSummary = {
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
