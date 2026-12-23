import { defineConfig } from "@playwright/test";

// scripts/with-stack.sh --server sets it. The test then goes there instead of to the mock.
const realServer = process.env.AI_MEET_SERVER;

// Needs scripts/with-stack.sh. Cameras, microphones and screens are all synthetic.
export default defineConfig({
  testDir: "e2e",
  ...(realServer ? { testMatch: "real.spec.ts" } : { testIgnore: "real.spec.ts" }),
  workers: 1,
  timeout: 90_000,
  expect: { timeout: 10_000 },
  use: {
    baseURL: realServer ?? "http://127.0.0.1:24500",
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
    command: "pnpm exec vite --port 24500 --strictPort",
    url: "http://127.0.0.1:24500",
    env: { API_PROXY_TARGET: "http://127.0.0.1:24501" },
    reuseExistingServer: false,
  },
});
