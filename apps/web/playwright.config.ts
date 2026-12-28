import { defineConfig } from "@playwright/test";
import { API_PORT, WEB_ORIGIN, WEB_PORT } from "./e2e/ports";

// scripts/with-stack.sh --server sets it. The test then goes there instead of to the mock.
const realServer = process.env.CLOWDERMEET_SERVER;

// Needs scripts/with-stack.sh. Cameras, microphones and screens are all synthetic.
export default defineConfig({
  testDir: "e2e",
  ...(realServer ? { testMatch: "real.spec.ts" } : { testIgnore: "real.spec.ts" }),
  workers: 1,
  timeout: 90_000,
  expect: { timeout: 10_000 },
  use: {
    baseURL: realServer ?? WEB_ORIGIN,
    locale: "ja-JP",
    trace: "off",
    // The full browser in its new headless mode. The headless shell reports a refused permission
    // differently from a real browser.
    channel: "chromium",
    launchOptions: {
      args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", "--mute-audio"],
    },
  },
  webServer: realServer ? undefined : {
    // Not with `pnpm exec`: where something is missing, that would install it before anything else.
    command: `./node_modules/.bin/vite --port ${WEB_PORT} --strictPort`,
    url: WEB_ORIGIN,
    env: {
      API_PROXY_TARGET: `http://127.0.0.1:${API_PORT}`,
      // So that the tests run beside a dev server, and beside somebody at work.
      VITE_CACHE_DIR: `node_modules/.vite-e2e-${WEB_PORT}`,
      VITE_NO_WATCH: "1",
    },
    reuseExistingServer: false,
  },
});
