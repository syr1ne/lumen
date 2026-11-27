import { type Browser, expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Appearance preferences: synced to the account (live, and after a reload
// in another browser), the theme kept per device, and Spotlight. Signs in
// on its own, so it can run after the other specs or alone.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const GAZETTE = `http://127.0.0.1:${FEED_PORT}/feed.xml`;

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  const res = await page.request.post(path, { data: { email: EMAIL, password: PASSWORD } });
  expect(res.ok()).toBe(true);
}

/** A second browser (its own storage), signed in to the same account. */
async function otherDevice(browser: Browser) {
  const context = await browser.newContext();
  const page = await context.newPage();
  await signIn(page);
  return { context, page };
}

/** Picks a choice cell (a radio drawn as a cell: people click the cell). */
const choose = (page: Page, name: string) =>
  page.locator("label", { has: page.getByRole("radio", { name, exact: true }) }).click();

const rootStyle = (page: Page, name: string) =>
  page.evaluate((n) => document.documentElement.style.getPropertyValue(n), name);

test.beforeEach(async ({ page }) => {
  await signIn(page);
  // Start from an empty account document.
  const res = await page.request.put("/api/v1/account/preferences", { data: { prefs: {} } });
  expect(res.ok()).toBe(true);
});

test("reading settings sync to another browser; the theme stays on its device", async ({ page, browser }) => {
  await page.goto("/settings/appearance");
  await choose(page, "Loose");
  await choose(page, "Dark");
  await expect.poll(() => rootStyle(page, "--read-lh")).toBe("2");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  // Saved to the account shortly after.
  await expect
    .poll(async () => (await (await page.request.get("/api/v1/account/preferences")).json()).prefs)
    .toMatchObject({ readerLineHeight: 2 });
  const saved = (await (await page.request.get("/api/v1/account/preferences")).json()).prefs;
  expect(saved.theme).toBeUndefined();

  const other = await otherDevice(browser);
  await other.page.goto("/settings/appearance");
  await expect(other.page.getByRole("radio", { name: "Loose" })).toBeChecked();
  await expect.poll(() => rootStyle(other.page, "--read-lh")).toBe("2");
  // The theme override stayed on the first device.
  await expect(other.page.getByRole("radio", { name: "Same as the system" })).toBeChecked();
  await expect(other.page.locator("html")).not.toHaveAttribute("data-theme", /.+/);

  // A change on one device shows up live on the other.
  await choose(page, "Blue");
  await expect(other.page.locator("html")).toHaveAttribute("data-accent", "");
  await expect.poll(() => rootStyle(other.page, "--accent-light")).toBe("#1d4ed8");
  await expect(other.page.getByRole("radio", { name: "Blue" })).toBeChecked();

  // And everything is still there after a reload.
  await page.reload();
  await expect(page.getByRole("radio", { name: "Loose" })).toBeChecked();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await other.context.close();
});

test("Spotlight highlights a word in the list and the reader; hidden toolbar cells go", async ({ page }) => {
  const res = await page.request.post("/api/v1/subscriptions", { data: { url: GAZETTE } });
  expect([201, 409]).toContain(res.status());
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    expect(lib.subscriptions.find((s: { url: string }) => s.url === GAZETTE)?.last_success_at).toBeTruthy();
  }).toPass({ timeout: 20_000 });

  await page.goto("/settings/appearance");
  await page.getByRole("button", { name: "Add a rule" }).click();
  const pattern = page.getByLabel("Word or pattern");
  await pattern.fill("release");
  await pattern.press("Tab");
  // The preview marks it at once.
  await expect(page.locator(".spot-preview mark.spot")).toHaveText("release");
  await pattern.fill("story");
  await pattern.press("Tab");
  // Hide the star from the reader toolbar.
  await page.getByRole("button", { name: "Show Star" }).click();

  await page.getByRole("link", { name: "Back to reading" }).click();
  await page
    .getByRole("navigation", { name: "Library" })
    .getByRole("link", { name: /E2E Gazette/ })
    .click();
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.locator("mark.spot", { hasText: "story" }).first()).toBeVisible();
  await list.getByText("First", { exact: false }).first().click();
  const reader = page.getByRole("region", { name: "Reader" });
  await expect(reader.locator("h1 mark.spot")).toHaveText("story");
  await expect(reader.getByRole("button", { name: /Mark as (read|unread)/ })).toBeVisible();
  await expect(reader.getByRole("button", { name: /^(Star|Remove star)$/ })).toHaveCount(0);
});

test("custom CSS stays on its device, and safe mode turns it off", async ({ page }) => {
  await page.goto("/settings/appearance");
  await page.getByRole("textbox", { name: "Custom CSS" }).fill(".settings-main { outline: 3px solid red; }");
  await expect(page.locator("style#lumen-custom-css")).toHaveCount(1);
  await page.goto("/settings/appearance?safe");
  await expect(
    page.getByRole("status").filter({ hasText: "Safe mode: custom CSS is off." }).first(),
  ).toBeVisible();
  await expect(page.locator("style#lumen-custom-css")).toHaveCount(0);
  await page.getByRole("button", { name: "Leave safe mode" }).first().click();
  await expect(page.locator("style#lumen-custom-css")).toHaveCount(1);
  const prefs = (await (await page.request.get("/api/v1/account/preferences")).json()).prefs;
  expect(prefs.customCss).toBeUndefined();
  await page.getByRole("button", { name: "Clear" }).click();
  await expect(page.locator("style#lumen-custom-css")).toHaveCount(0);
});

test("interface size: Default is 90%; Smaller 80%, Larger 100%, Largest 110%", async ({ page }) => {
  await page.goto("/settings/appearance");
  const size = page.getByRole("group", { name: "Interface size" });
  const pick = (name: string) =>
    size.locator("label", { has: page.getByRole("radio", { name, exact: true }) }).click();
  await expect(size.getByRole("radio", { name: "Default", exact: true })).toBeChecked();
  await expect.poll(() => rootStyle(page, "--ui-scale")).toBe("0.9");
  await pick("Smaller");
  await expect.poll(() => rootStyle(page, "--ui-scale")).toBe("0.8");
  await pick("Larger");
  await expect.poll(() => rootStyle(page, "--ui-scale")).toBe("");
  await pick("Largest");
  await expect.poll(() => rootStyle(page, "--ui-scale")).toBe("1.1");
  await pick("Default");
  await expect.poll(() => rootStyle(page, "--ui-scale")).toBe("0.9");
});
