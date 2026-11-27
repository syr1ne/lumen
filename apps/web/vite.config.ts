import { readFileSync } from "node:fs";
import solid from "vite-plugin-solid";
import { defineConfig } from "vitest/config";

const pkg = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")) as {
  version: string;
};

export default defineConfig({
  plugins: [solid()],
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
  },
  build: {
    target: "es2022",
    // The desktop shell bundles this folder (apps/desktop/tauri.conf.json).
    outDir: "dist",
    // Fonts stay files: the CSP allows fonts only from this origin
    // (`font-src 'self'`), so small subsets inlined as data: URLs were blocked.
    assetsInlineLimit: (file) => (/\.(woff2?|ttf|otf)$/.test(file) ? false : undefined),
  },
  server: {
    // `pnpm dev`: the API on a local lumen-server (LUMEN_API, default
    // http://127.0.0.1:8080). Proxied, so the page and the API share an origin.
    proxy: {
      "/api": { target: process.env.LUMEN_API ?? "http://127.0.0.1:8080" },
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
