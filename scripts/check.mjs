// Checks the running media stack from the Mac's side. Exits with 1 if anything is wrong.
import { execFileSync } from "node:child_process";
import { connect } from "node:net";
import { fileURLToPath } from "node:url";
import { signToken } from "./livekit-token.mjs";

process.loadEnvFile(fileURLToPath(new URL("../.env", import.meta.url)));
const api = process.env.LIVEKIT_URL.replace(/^ws/, "http");

async function twirp(method, grant) {
  const token = signToken({ identity: "check", video: grant });
  const response = await fetch(`${api}/twirp/livekit.${method}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` },
    body: "{}",
  });
  if (!response.ok) throw new Error(`HTTP ${response.status} ${await response.text()}`);
}

function containersHealthy() {
  const output = execFileSync(
    "docker",
    ["ps", "--filter", "label=com.docker.compose.project=clowdermeet-dev", "--format", "{{.Label \"com.docker.compose.service\"}} {{.Status}}"],
    { encoding: "utf8" },
  );
  const lines = output.trim().split("\n");
  for (const service of ["postgres", "redis", "livekit", "egress"]) {
    const line = lines.find((candidate) => candidate.startsWith(`${service} `));
    if (!line?.includes("(healthy)")) throw new Error(line ?? `${service} is not running`);
  }
}

function tcpOpen(port) {
  return new Promise((resolve, reject) => {
    const socket = connect(port, "127.0.0.1", () => {
      socket.destroy();
      resolve();
    });
    socket.setTimeout(2000, () => socket.destroy(new Error("timeout")));
    socket.on("error", reject);
  });
}

const checks = {
  "containers healthy": containersHealthy,
  "LiveKit accepts the API key": () => twirp("RoomService/ListRooms", { roomList: true }),
  "LiveKit reaches the egress store": () => twirp("Egress/ListEgress", { roomRecord: true }),
  "media TCP port 7881 open": () => tcpOpen(7881),
};

for (const [name, check] of Object.entries(checks)) {
  try {
    await check();
    console.log(`ok    ${name}`);
  } catch (error) {
    console.log(`FAIL  ${name}: ${error.message}`);
    process.exitCode = 1;
  }
}
