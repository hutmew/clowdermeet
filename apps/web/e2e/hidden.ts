// Tabs that the browser hides like those of real people. Playwright has every page of its own looked at all the time,
// and switches off what a browser does to hidden ones. So these are opened without it, and can only run scripts.
import type { Browser, LaunchOptions } from "@playwright/test";

/** For a browser that is as hard on hidden tabs after 2 seconds as it otherwise is after 5 minutes. */
export const hardOnHiddenTabs: LaunchOptions = {
  ignoreDefaultArgs: [
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
  ],
  args: ["--enable-features=IntensiveWakeUpThrottling:grace_period_seconds/2"],
};

export type Tab = {
  /** Resolves to what the script does. */
  run: <T>(script: string) => Promise<T>;
  /** In front of the others, which are hidden then. */
  show: () => Promise<void>;
};

/** A window of its own. Resolves to what opens a tab in it. */
export async function openWindow(browser: Browser): Promise<(url: string) => Promise<Tab>> {
  const session = await browser.newBrowserCDPSession();
  const { browserContextId } = await session.send("Target.createBrowserContext");
  type Reply = { id: number; result?: { result: { value: unknown }; exceptionDetails?: { text: string } } };
  const waiting = new Map<number, (reply: Reply) => void>();
  session.on("Target.receivedMessageFromTarget", ({ message }) => {
    const reply = JSON.parse(message) as Reply;
    waiting.get(reply.id)?.(reply);
  });

  return async (url) => {
    const { targetId } = await session.send("Target.createTarget", { url, browserContextId });
    const { sessionId } = await session.send("Target.attachToTarget", { targetId, flatten: false });
    return {
      async run<T>(script: string) {
        const id = waiting.size + 1;
        const reply = new Promise<Reply>((resolve) => waiting.set(id, resolve));
        const params = { expression: script, awaitPromise: true, returnByValue: true };
        const message = JSON.stringify({ id, method: "Runtime.evaluate", params });
        await session.send("Target.sendMessageToTarget", { sessionId, message });
        const { result } = await reply;
        if (!result || result.exceptionDetails) throw new Error(result?.exceptionDetails?.text ?? "the tab is gone");
        return result.result.value as T;
      },
      async show() {
        await session.send("Target.activateTarget", { targetId });
      },
    };
  };
}
