// Stands in for the desktop app that somebody wants to log in to, on the web's side of it.
import { createHash, randomBytes } from "node:crypto";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

/** Waits on this computer until a browser comes with a code, like the app does after its ログイン. */
export async function waitLikeTheApp() {
  const verifier = randomBytes(32).toString("hex");
  const challenge = createHash("sha256").update(verifier).digest("hex");
  /** Everything that has arrived so far. */
  const codes: string[] = [];
  const server = createServer((request, response) => {
    const code = new URL(request.url!, "http://app").searchParams.get("code");
    if (code) codes.push(code);
    response.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end("<h1>アプリに戻ってください</h1>");
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address() as AddressInfo;
  const close = () => {
    server.closeAllConnections();
    server.close();
  };
  return { address: `/app-login#port=${port}&challenge=${challenge}`, verifier, codes, close };
}
