import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  // The second page is the one that Egress records.
  build: { rolldownOptions: { input: ["index.html", "egress/index.html"] } },
  server: {
    host: "127.0.0.1",
    port: 5183,
    // Invite links carry this port, so moving to another one silently would break them.
    strictPort: true,
    // The end-to-end tests point this at their mock.
    proxy: { "/api": process.env.API_PROXY_TARGET ?? "http://127.0.0.1:8787" },
  },
});
