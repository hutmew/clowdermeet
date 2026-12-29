import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";
import { licenses } from "./licenses.ts";

/** Every address under /gallery is one page, which the build does not know. See src/gallery. */
const gallery: Plugin = {
  name: "gallery",
  apply: "serve",
  configureServer({ middlewares }) {
    middlewares.use((request, _response, next) => {
      if (/^\/gallery(\/[^.?]*)?(\?|$)/.test(request.url ?? "")) request.url = "/gallery/index.html";
      next();
    });
  },
};

export default defineConfig({
  plugins: [react(), gallery, licenses],
  // Two dev servers must not share a cache, and Vite refuses to start a second one that would.
  cacheDir: process.env.VITE_CACHE_DIR,
  // The second page is the one that Egress records.
  build: { rolldownOptions: { input: ["index.html", "egress/index.html"] } },
  server: {
    host: "127.0.0.1",
    port: 5183,
    // Invite links carry this port, so moving to another one silently would break them.
    strictPort: true,
    // The tests set it, so that somebody working on a file does not reload the page they are on.
    watch: process.env.VITE_NO_WATCH ? null : undefined,
    // Otherwise it gives out the whole repository: the recordings, and the secret that opens the saved keys.
    fs: { allow: [".", "../../node_modules"] },
    // The end-to-end tests point this at their mock.
    proxy: { "/api": process.env.API_PROXY_TARGET ?? "http://127.0.0.1:8787" },
  },
});
