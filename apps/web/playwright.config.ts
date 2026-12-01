import { defineConfig, devices } from "@playwright/test";

// The server is started outside Playwright (see e2e/README.md): a
// lumen-server serving the built web client (LUMEN_WEB_DIR=dist) with a fresh
// database. The tests start their own feed server on FEED_PORT.
export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/global-setup.ts",
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: process.env.LUMEN_E2E_URL ?? "http://127.0.0.1:18080",
    locale: "en-US",
    trace: "retain-on-failure",
    // The offline worker would cache across tests; e2e/9-offline.spec.ts allows it.
    serviceWorkers: "block",
  },
  projects: [
    {
      name: "desktop",
      testIgnore: /phone\.spec\.ts/,
      use: { ...devices["Desktop Chrome"], viewport: { width: 1400, height: 900 } },
    },
    // The desktop app is WebKit: the specs for what showed only there.
    {
      name: "webkit",
      testMatch: /9-videos-grid\.spec\.ts/,
      use: { ...devices["Desktop Safari"], viewport: { width: 1400, height: 900 } },
    },
    // Phones (lu-hpw): the thumb layout, after the desktop specs set the
    // account up. `pnpm e2e --project phone` alone needs that account.
    { name: "phone", testMatch: /phone\.spec\.ts/, use: { ...devices["iPhone 15"] } },
  ],
});
