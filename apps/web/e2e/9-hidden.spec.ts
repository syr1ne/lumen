import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Hidden feeds (ADR 0018): hiding from the sidebar, unlocking with the
// account password (then a separate one), the Hidden tab by category and in
// each category's layout, and locking again. Leaves everything shown and
// locked for the specs after it.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const SEPARATE = "hidden things only";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

interface Sub {
  id: number;
  feed_id: number;
  url: string;
  hidden: boolean;
  last_success_at?: string | null;
}

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  await page.request.post(path, { data: { email: EMAIL, password: PASSWORD } });
}

async function subs(page: Page, includeHidden = false): Promise<Sub[]> {
  const q = includeHidden ? "?include_hidden=true" : "";
  return (await (await page.request.get(`/api/v1/library${q}`)).json()).subscriptions;
}

async function follow(page: Page, path: string, view: number): Promise<Sub> {
  const res = await page.request.post("/api/v1/subscriptions", {
    data: { url: `${BASE}${path}`, view_type: view },
  });
  expect([201, 409]).toContain(res.status());
  let found: Sub | undefined;
  await expect(async () => {
    found = (await subs(page)).find((s) => s.url === `${BASE}${path}`);
    expect(found?.last_success_at).toBeTruthy();
  }).toPass({ timeout: 20_000 });
  return found as Sub;
}

const sidebar = (page: Page) => page.getByRole("navigation", { name: "Library" });
const strip = (page: Page) => page.getByRole("navigation", { name: "Categories" });
const group = (page: Page, name: string) =>
  sidebar(page)
    .locator(".category-group")
    .filter({ has: page.locator(".group-label", { hasText: name }) });

async function unlockFromStrip(page: Page, password: string) {
  await strip(page).getByRole("button", { name: "Unlock hidden feeds" }).click();
  const dialog = page.getByRole("dialog", { name: "Unlock hidden feeds" });
  await dialog.getByLabel(/Password/).fill(password);
  await dialog.getByRole("button", { name: "Unlock" }).click();
}

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

/** Shows every hidden feed again and locks (before and after: whatever happened). */
async function showEverything(page: Page) {
  await signIn(page);
  await page.request.put("/api/v1/account/hidden/password", { data: { current: SEPARATE, new: null } });
  await page.request.post("/api/v1/account/hidden/unlock", { data: { password: PASSWORD } });
  for (const s of await subs(page, true)) {
    if (s.hidden) await page.request.patch(`/api/v1/subscriptions/${s.id}`, { data: { hidden: false } });
  }
  await page.request.post("/api/v1/account/hidden/lock");
}

test.beforeAll(async ({ browser }) => {
  const page = await browser.newPage();
  await showEverything(page);
  await page.close();
});

test.afterAll(async ({ browser }) => {
  const page = await browser.newPage();
  await showEverything(page);
  await page.close();
});

test("hide a feed from its menu: it vanishes", async ({ page }) => {
  await follow(page, "/secrets.xml", 0);
  await page.goto("/");
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("Secret one")).toBeVisible();
  await sidebar(page)
    .getByRole("link", { name: /E2E Secrets/ })
    .click({ button: "right" });
  await page.getByRole("menuitem", { name: "Hide" }).click();
  await expect(page.getByText("E2E Secrets is hidden")).toBeVisible();
  await expect(sidebar(page).getByRole("link", { name: /E2E Secrets/ })).toHaveCount(0);
  await expect(list.getByText("Secret one")).toHaveCount(0);
  // Gone from the server's answers too, and nothing but the lock hints at it.
  expect((await subs(page)).some((s) => s.url === `${BASE}/secrets.xml`)).toBe(false);
  const search = await (await page.request.get("/api/v1/entries?q=secret")).json();
  expect(search.entries).toEqual([]);
  await expect(strip(page).getByRole("link", { name: /Hidden/ })).toHaveCount(0);
  await expect(strip(page).getByRole("button", { name: "Unlock hidden feeds" })).toBeVisible();
});

test("unlock with the account password: the Hidden tab lists hidden feeds by category, in their layout", async ({
  page,
}) => {
  const gallery = await follow(page, "/gallery.xml", 2);
  await page.request.patch(`/api/v1/subscriptions/${gallery.id}`, { data: { hidden: true } });
  await page.goto("/");
  await unlockFromStrip(page, PASSWORD);
  await expect(page).toHaveURL(/\/hidden$/);
  await expect(strip(page).getByRole("link", { name: /^Hidden/ })).toHaveAttribute("aria-current", "page");
  await expect(group(page, "Articles").getByRole("link", { name: /E2E Secrets/ })).toBeVisible();
  await expect(group(page, "Pictures").getByRole("link", { name: /E2E Gallery/ })).toBeVisible();
  await expect(page.getByRole("region", { name: "Entries" }).getByText("Secret one")).toBeVisible();

  // A hidden Pictures feed shows as the pictures grid (no reader column).
  await group(page, "Pictures")
    .getByRole("link", { name: /E2E Gallery/ })
    .click();
  await expect(page).toHaveURL(new RegExp(`/hidden/feed/${gallery.feed_id}$`));
  await expect(
    page.getByRole("region", { name: "Entries" }).getByRole("button", { name: "Mountain" }),
  ).toBeVisible();
  await expect(page.getByRole("region", { name: "Reader" })).toBeHidden();

  // Even unlocked, hidden entries stay out of Everything.
  await strip(page)
    .getByRole("link", { name: /^Everything/ })
    .click();
  await expect(page.getByRole("region", { name: "Entries" }).getByText("Secret one")).toHaveCount(0);
  await expect(sidebar(page).getByRole("link", { name: /E2E Secrets/ })).toHaveCount(0);
});

test("lock: the Hidden tab and its feeds are gone", async ({ page }) => {
  await page.goto("/");
  await unlockFromStrip(page, PASSWORD);
  await expect(page).toHaveURL(/\/hidden$/);
  await strip(page).getByRole("button", { name: "Lock hidden feeds" }).click();
  await expect(page).toHaveURL(/\/$/);
  await expect(strip(page).getByRole("link", { name: /^Hidden/ })).toHaveCount(0);
  await expect(strip(page).getByRole("button", { name: "Unlock hidden feeds" })).toBeVisible();
  await page.goto("/hidden");
  await expect(page).toHaveURL(/\/$/);
  expect((await page.request.get("/api/v1/library?include_hidden=true")).status()).toBe(403);
});

test("a separate password for hidden feeds, then back to the account password", async ({ page }) => {
  await page.goto("/settings/account");
  const section = page.getByRole("region", { name: /Hidden feeds/ });
  await expect(section.getByTestId("hidden-state")).toHaveText("Locked");
  await section.getByRole("button", { name: "Unlock hidden feeds" }).click();
  const dialog = page.getByRole("dialog", { name: "Unlock hidden feeds" });
  await dialog.getByLabel(/Password/).fill(PASSWORD);
  await dialog.getByRole("button", { name: "Unlock" }).click();
  await expect(section.getByTestId("hidden-state")).toHaveText("Unlocked");

  await section.getByLabel("A separate password").check();
  await section.getByLabel("Current password", { exact: true }).fill(PASSWORD);
  await section.getByLabel("New password for hidden feeds").fill(SEPARATE);
  await section.getByLabel("Password again").fill(SEPARATE);
  await section.getByRole("button", { name: "Use this password" }).click();
  await expect(section.getByText("Hidden feeds now unlock with their own password.")).toBeVisible();
  await section.getByRole("button", { name: "Lock hidden feeds" }).click();
  await expect(section.getByTestId("hidden-state")).toHaveText("Locked");

  // The account password no longer unlocks them; the separate one does.
  await section.getByRole("button", { name: "Unlock hidden feeds" }).click();
  await expect(dialog.getByText("Enter the password for hidden feeds.", { exact: false })).toBeVisible();
  await dialog.getByLabel(/Password/).fill(PASSWORD);
  await dialog.getByRole("button", { name: "Unlock" }).click();
  await expect(dialog.getByText("That password is wrong.")).toBeVisible();
  await dialog.getByLabel(/Password/).fill(SEPARATE);
  await dialog.getByRole("button", { name: "Unlock" }).click();
  await expect(section.getByTestId("hidden-state")).toHaveText("Unlocked");

  // Back to the account password (needs the separate one).
  await section.getByLabel("Your account password").check();
  await section.getByLabel("Current password for hidden feeds").fill(SEPARATE);
  await section.getByRole("button", { name: "Use the account password" }).click();
  await expect(section.getByText("Hidden feeds now unlock with your account password.")).toBeVisible();
  await section.getByRole("button", { name: "Lock hidden feeds" }).click();
});
