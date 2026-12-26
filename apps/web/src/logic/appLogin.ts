/** What the desktop app has put behind the # of the address that it opens. */
export type AppLogin = {
  /** On this computer, where the app waits for the code. */
  port: number;
  /** Belongs to this one attempt to log in. */
  challenge: string;
};

/** Null if the app cannot have made this. Then nobody is asked anything, and nothing is opened. */
export function readAppLogin(hash: string): AppLogin | null {
  const parts = new URLSearchParams(hash.replace(/^#/, ""));
  const port = parts.get("port") ?? "";
  const challenge = parts.get("challenge") ?? "";
  if (!/^[1-9][0-9]{3,4}$/.test(port) || Number(port) < 1024 || Number(port) > 65535) return null;
  if (!/^[0-9a-f]{64}$/.test(challenge)) return null;
  return { port: Number(port), challenge };
}

/** Where the app waits. */
export const answerAddress = ({ port }: AppLogin, code: string) =>
  `http://127.0.0.1:${port}/?code=${encodeURIComponent(code)}`;
