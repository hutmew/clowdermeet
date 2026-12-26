// Who is logged in in this browser. The login itself is in a cookie that scripts cannot read, so a page asks the
// server. All tabs share the cookie, and tell each other when it changes.
import * as api from "./api";
import type { Account } from "./generated/protocol";

/** Null if nobody is logged in. */
export async function currentAccount(): Promise<Account | null> {
  try {
    return await api.getAccount();
  } catch (error) {
    const failure = api.toApiFailure(error);
    if (failure.kind === "api" && failure.code === "login_required") return null;
    throw error;
  }
}

export const logIn = (email: string, password: string) => telling(api.logIn({ email, password }));

export const logOut = () => telling(api.logOut());

/** With the token of a password link. It logs this browser in as well. */
export const setPassword = (token: string, password: string) => telling(api.setPassword({ token, password }));

let opened: BroadcastChannel | undefined;
/** One for the whole page, because a channel hears everything but what it has said itself. */
const otherTabs = () => (opened ??= new BroadcastChannel("clowdermeet:login"));

async function telling<T>(change: Promise<T>): Promise<T> {
  const result = await change;
  otherTabs().postMessage("changed");
  return result;
}

/**
 * Calls `then` whenever another tab has logged in or out, or has used a password link. From then on the requests of this
 * page have the rights of that login. Returns how to stop.
 */
export function onLoginElsewhere(then: () => void): () => void {
  const listener = () => then();
  otherTabs().addEventListener("message", listener);
  return () => otherTabs().removeEventListener("message", listener);
}
