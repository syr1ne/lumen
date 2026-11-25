import { defineConfig, devices } from "@playwright/test";

const LUMEN = Number(process.env.E2E_PORT ?? 8477);
const FIXTURES = Number(process.env.FIXTURES_PORT ?? 8478);

/**
 * End-to-end tests run against a real lumen-server (fresh data folder) and a
 * local fixture server for feeds and media, so no internet is needed.
 * Tests share one server and run one at a time; each uses its own feed seed.
 */
export default defineConfig({
  testDir: "./tests",
  fullyParallel: false,
  workers: 1,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  timeout: 45_000,
  expect: { timeout: 10_000 },
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${LUMEN}`,
    viewport: { width: 1440, height: 900 },
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    // Creates the account and saves its session (tests/auth.setup.ts).
    { name: "setup", testMatch: /auth\.setup\.ts/ },
    {
      name: "chromium",
      dependencies: ["setup"],
      use: {
        ...devices["Desktop Chrome"],
        storageState: ".auth/state.json",
        viewport: { width: 1440, height: 900 },
        launchOptions: { args: ["--autoplay-policy=no-user-gesture-required", "--mute-audio"] },
      },
    },
  ],
  webServer: [
    {
      command: "node fixtures-server.mjs",
      url: `http://127.0.0.1:${FIXTURES}/health`,
      reuseExistingServer: !process.env.CI,
      env: { FIXTURES_PORT: String(FIXTURES) },
    },
    {
      command: "../scripts/e2e-server.sh",
      url: `http://127.0.0.1:${LUMEN}/api/health`,
      reuseExistingServer: !process.env.CI,
      timeout: 600_000,
      env: { E2E_PORT: String(LUMEN) },
    },
  ],
});
