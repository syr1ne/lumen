import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Offline reading and push (batch B11). The other specs block service
// workers (playwright.config.ts); these need one. Runs after
// 1-reader.spec.ts (which creates the account); works on its own too.
test.describe.configure({ mode: "serial" });
test.use({ serviceWorkers: "allow" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";
const FEED = `http://127.0.0.1:${FEED_PORT}/feed.xml`;

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  if (meta.setup_required) {
    await page.request.post("/api/v1/auth/signup", { data: { username: USERNAME, password: PASSWORD } });
  } else {
    await page.request.post("/api/v1/auth/login", { data: { username: USERNAME, password: PASSWORD } });
  }
}

/** The Gazette's feed id and its "First story" entry id (subscribing if needed). */
async function gazette(page: Page): Promise<{ feedId: number; entryId: number }> {
  const res = await page.request.post("/api/v1/subscriptions", { data: { url: FEED, view_type: 0 } });
  expect([201, 409]).toContain(res.status());
  let feedId = 0;
  let entryId = 0;
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    const sub = lib.subscriptions.find((s: { url: string }) => s.url === FEED);
    expect(sub?.last_success_at).toBeTruthy();
    feedId = sub.feed_id;
    const list = await (await page.request.get(`/api/v1/entries?feed_id=${feedId}&limit=50`)).json();
    const first = list.entries.find((e: { title: string }) => e.title === "First story");
    expect(first).toBeTruthy();
    entryId = first.id;
  }).toPass({ timeout: 20_000 });
  return { feedId, entryId };
}

/** Waits until the service worker controls the page. */
async function controlled(page: Page) {
  await page.waitForFunction(() => navigator.serviceWorker?.controller !== null, undefined, {
    timeout: 15_000,
  });
}

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("offline: read a cached entry, star it, and it syncs when back online", async ({ page, context }) => {
  const { feedId, entryId } = await gazette(page);
  const starredBefore = Boolean(
    (await (await page.request.get(`/api/v1/entries/${entryId}`)).json()).starred_at,
  );
  const url = `/feed/${feedId}?entry=${entryId}`;

  // Online: the worker installs and takes over, then the page loads through it.
  await page.goto(url);
  await controlled(page);
  await page.reload();
  const reader = page.getByRole("region", { name: "Reader" });
  await expect(reader.getByRole("heading", { name: "First story" })).toBeVisible();
  // Online: no connection mark next to the logo.
  await expect(page.getByTestId("live-mark")).toHaveCount(0);

  // Offline: the app opens from the device, with the article.
  await context.setOffline(true);
  await page.reload();
  await expect(reader.getByRole("heading", { name: "First story" })).toBeVisible();
  await expect(reader.getByText("Hello from the first story.")).toBeVisible();
  await expect(page.getByTestId("live-mark")).toHaveText(/offline/i);
  await expect(
    page.getByRole("navigation", { name: "Library" }).getByRole("link", { name: /E2E Gazette/ }),
  ).toBeVisible();

  // Star (or unstar) it offline: it shows at once and waits to sync.
  // (A button, not the key: other specs may rebind keys on this account.)
  await reader.getByRole("button", { name: starredBefore ? "Remove star" : "Star", exact: true }).click();
  await expect(
    reader.getByRole("button", { name: starredBefore ? "Star" : "Remove star", exact: true }),
  ).toBeVisible();
  await expect(page.getByTestId("changes-waiting")).toBeVisible();
  const server = await (await page.request.get(`/api/v1/entries/${entryId}`).catch(() => null))?.json();
  if (server) expect(Boolean(server.starred_at)).toBe(starredBefore);

  // Back online: the change reaches the server.
  await context.setOffline(false);
  await expect(page.getByTestId("changes-waiting")).toBeHidden({ timeout: 20_000 });
  await expect(async () => {
    const entry = await (await page.request.get(`/api/v1/entries/${entryId}`)).json();
    expect(Boolean(entry.starred_at)).toBe(!starredBefore);
  }).toPass({ timeout: 10_000 });

  // Put it back for the other specs.
  await page.request.post("/api/v1/entries/state", { data: { ids: [entryId], starred: starredBefore } });
});

test("push: allow notifications and turn push on for this browser", async ({ page, context, baseURL }) => {
  await context.grantPermissions(["notifications"], { origin: new URL(baseURL ?? "").origin });
  // Headless Chromium has no push service and reports notifications as
  // denied even when granted: stand in for the permission and the browser's
  // subscription (the requests to the server are real).
  await page.addInitScript(() => {
    Object.defineProperty(Notification, "permission", { get: () => "granted" });
    Notification.requestPermission = async () => "granted";
    let current: unknown = null;
    const sub = {
      endpoint: `https://push.lumen.invalid/e2e-${Date.now()}`,
      toJSON: () => ({
        endpoint: sub.endpoint,
        keys: {
          p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
          auth: "BTBZMqHH6r4Tts7J_aSIgg",
        },
      }),
      unsubscribe: async () => {
        current = null;
        return true;
      },
    };
    PushManager.prototype.subscribe = async () => {
      current = sub;
      return sub as unknown as PushSubscription;
    };
    PushManager.prototype.getSubscription = async () => current as PushSubscription | null;
  });
  // Start without devices left over from earlier runs.
  const before = await (await page.request.get("/api/v1/push")).json();
  for (const d of before.devices) await page.request.delete(`/api/v1/push/subscriptions/${d.id}`);
  await page.goto("/settings/notifications");
  await controlled(page);
  await expect(page.getByText("Notifications are allowed in this browser.")).toBeVisible();

  const toggle = page.getByRole("switch", { name: /Push to this browser/ });
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  const device = page.getByTestId("push-device");
  await expect(device).toHaveCount(1);
  await expect(device).toContainText(/this device/i);

  // The test goes to the (unreachable) push service and reports it.
  await page.getByRole("button", { name: "Send a test notification" }).click();
  await expect(page.getByText(/Test sent: 0 delivered, 1 failed/)).toBeVisible({ timeout: 20_000 });
  await expect(device).toContainText("Last try failed");

  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await expect(page.getByTestId("push-device")).toHaveCount(0);
});
