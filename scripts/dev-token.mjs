// Prints a one hour LiveKit token, for trying a client before the server can issue one.
//   node scripts/dev-token.mjs <room> <identity> [--hidden]
// --hidden gives the recorder's kind of token: subscribe only and invisible to the others.
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { signToken } from "./livekit-token.mjs";

process.loadEnvFile(fileURLToPath(new URL("../.env", import.meta.url)));
const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: { hidden: { type: "boolean", default: false } },
});
const [room, identity] = positionals;
if (!room || !identity) {
  console.error("usage: node scripts/dev-token.mjs <room> <identity> [--hidden]");
  process.exit(2);
}

const hidden = { hidden: true, canPublish: false, canPublishData: false };
console.log(
  signToken({
    identity,
    name: identity,
    ttlSeconds: 3600,
    video: { roomJoin: true, room, ...(values.hidden ? hidden : {}) },
  }),
);
