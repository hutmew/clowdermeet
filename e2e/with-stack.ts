// See scripts/with-stack.sh
import { spawn } from "node:child_process";
import { once } from "node:events";
import { serverProgram, Stack } from "./lib/stack.ts";

const command = process.argv.slice(2);
const withServer = command[0] === "--server";
if (withServer) command.shift();
const [program, ...args] = command;

const stack = new Stack("with", 18180);
try {
  await stack.startMedia();
  if (withServer) {
    await stack.useServices({ speech: "elevenlabs", summary: "anthropic" });
    await stack.startServer();
  }
  // A command that makes accounts needs the same program. This server sends no mail. A test that wants one that does
  // starts it itself, beside this one and therefore with another database.
  const ofServer = withServer && {
    CLOWDERMEET_SERVER: stack.api,
    E2E_SERVER: serverProgram,
    E2E_DATABASE_FOR_MAIL: await stack.anotherDatabase("for_mail"),
  };
  const env = { ...stack.env, ...ofServer };
  const [code] = await once(spawn(program!, args, { env, stdio: "inherit" }), "exit");
  process.exitCode = code ?? 1;
  // Our server went on whatever its requests were like, so the command may not have noticed.
  const { complaints } = stack.services;
  if (complaints.length > 0) {
    console.error(["The pretend services had something against requests of our server:", ...complaints].join("\n  "));
    process.exitCode ||= 1;
  }
} finally {
  await stack.stop();
}
