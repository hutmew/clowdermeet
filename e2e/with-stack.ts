// See scripts/with-stack.sh
import { spawn } from "node:child_process";
import { once } from "node:events";
import { Stack } from "./lib/stack.ts";

const command = process.argv.slice(2);
const withServer = command[0] === "--server";
if (withServer) command.shift();
const [program, ...args] = command;

const stack = new Stack("with", 18180);
try {
  await stack.startMedia();
  if (withServer) await stack.startServer();
  const env = { ...stack.env, ...(withServer && { CLOWDERMEET_SERVER: stack.api }) };
  const [code] = await once(spawn(program!, args, { env, stdio: "inherit" }), "exit");
  process.exitCode = code ?? 1;
} finally {
  await stack.stop();
}
