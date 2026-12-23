// Signs LiveKit access tokens with the keys in the environment, without any dependency.
import { createHmac } from "node:crypto";

const encode = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");

export function signToken({ identity, name, video, ttlSeconds = 60 }) {
  const now = Math.floor(Date.now() / 1000);
  const claims = {
    iss: process.env.LIVEKIT_API_KEY,
    sub: identity,
    name,
    nbf: now - 10,
    exp: now + ttlSeconds,
    video,
  };
  const body = `${encode({ alg: "HS256", typ: "JWT" })}.${encode(claims)}`;
  const signature = createHmac("sha256", process.env.LIVEKIT_API_SECRET).update(body).digest("base64url");
  return `${body}.${signature}`;
}
