import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { build, type Plugin } from "vite";
import solid from "vite-plugin-solid";
import { defineConfig } from "vitest/config";

const pkg = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")) as {
  version: string;
};

/**
 * Builds the service worker (src/sw/sw.ts) after the app, on its own, into
 * dist/sw.js (served at /sw.js, scope /). It learns this build's version
 * and the files index.html loads, to keep them for offline use.
 */
function serviceWorker(): Plugin {
  let outDir = "dist";
  let root = ".";
  return {
    name: "lumen-service-worker",
    apply: "build",
    configResolved(config) {
      root = config.root;
      outDir = resolve(config.root, config.build.outDir);
    },
    async closeBundle() {
      const html = readFileSync(join(outDir, "index.html"), "utf8");
      const shell = [...new Set([...html.matchAll(/(?:src|href)="(\/assets\/[^"]+)"/g)].map((m) => m[1]))];
      const version = createHash("sha256").update(html).digest("hex").slice(0, 12);
      await build({
        configFile: false,
        root,
        logLevel: "warn",
        define: {
          __SW_VERSION__: JSON.stringify(version),
          __SW_SHELL__: JSON.stringify(shell),
        },
        build: {
          outDir,
          emptyOutDir: false,
          copyPublicDir: false,
          target: "es2022",
          lib: {
            entry: resolve(root, "src/sw/sw.ts"),
            formats: ["iife"],
            name: "lumenSw",
            fileName: () => "sw.js",
          },
        },
      });
    },
  };
}

export default defineConfig({
  plugins: [solid(), serviceWorker()],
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
