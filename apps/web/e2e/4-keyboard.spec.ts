import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Keyboard: history while stepping through entries, the palette and help
// toggles, and rebinding a key in Settings › Shortcuts. Signs in on its own.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const GAZETTE = `http://127.0.0.1:${FEED_PORT}/feed.xml`;
const mod = process.platform === "darwin" ? "Meta" : "Control";

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  await page.request.post(path, { data: { email: EMAIL, password: PASSWORD } });
  const res = await page.request.post("/api/v1/subscriptions", { data: { url: GAZETTE } });
  expect([201, 409]).toContain(res.status());
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    expect(lib.subscriptions.find((s: { url: string }) => s.url === GAZETTE)?.last_success_at).toBeTruthy();
  }).toPass({ timeout: 20_000 });
}

/** The reader's star button (its label says what a click does). */
const starButton = (page: Page) =>
  page
    .getByRole("region", { name: "Reader" })
    .locator('button[aria-label="Star"], button[aria-label="Remove star"]');

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("j and k replace the history step: Back leaves the list", async ({ page }) => {
  await page.goto("/starred");
  await page
    .getByRole("navigation", { name: "Library" })
    .getByRole("link", { name: /E2E Gazette/ })
    .click();
  await expect(page).toHaveURL(/\/feed\/\d+$/);
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("First story", { exact: true })).toBeVisible();
  const reader = page.getByRole("region", { name: "Reader" });
  await page.keyboard.press("j");
  await expect(page).toHaveURL(/\?entry=\d+/);
  const first = page.url();
  await page.keyboard.press("j");
  await expect(page).not.toHaveURL(first);
  await page.keyboard.press("k");
  await expect(page).toHaveURL(first);
  await expect(reader.getByRole("heading")).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/\/starred$/);
});

test("⌘K and ? open and close their dialogs", async ({ page }) => {
  await page.goto("/");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await page.keyboard.press(`${mod}+k`);
  await expect(palette).toBeVisible();
  await expect(palette.getByRole("combobox")).toBeFocused();
  await page.keyboard.press(`${mod}+k`);
  await expect(palette).toBeHidden();

  const help = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await page.keyboard.press("?");
  await expect(help).toBeVisible();
  await expect(help.getByText("Navigate", { exact: true })).toBeVisible();
  await page.keyboard.press("?");
  await expect(help).toBeHidden();
});

test("the palette finds a feed once and full-text search", async ({ page }) => {
  await page.goto("/");
  await page.keyboard.press(`${mod}+k`);
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox").fill("gazette");
  await expect(palette.getByRole("option", { name: /^E2E Gazette/ })).toHaveCount(1);
  await expect(palette.getByRole("option", { name: /Search everything for “gazette”/ })).toBeVisible();
  await palette.getByRole("combobox").fill("second story");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\?q=second%20story|\?q=second\+story/);
});

test("rebind a key in settings, resolve a clash, and use it", async ({ page }) => {
  await page.goto("/settings/shortcuts");
  const row = page.getByRole("listitem").filter({ hasText: "Star / unstar" });
  await row.getByRole("button", { name: "Change S for “Star / unstar”" }).click();
  await expect(row.getByText("Press keys…")).toBeVisible();
  await page.keyboard.press("x");
  // A single key waits a moment for a possible second one (sequences).
  await expect(row.getByRole("button", { name: "Change X for “Star / unstar”" })).toBeVisible();
  await expect(row.getByText("Custom")).toBeVisible();

  // M belongs to "Mark read / unread": never saved as a clash.
  await row.getByRole("button", { name: "Change X for “Star / unstar”" }).click();
  await page.keyboard.press("m");
  const clash = row.getByRole("alert");
  await expect(clash).toContainText("M is already used by “Mark read / unread”");
  await clash.getByRole("button", { name: "Swap keys" }).click();
  await expect(row.getByRole("button", { name: "Change M for “Star / unstar”" })).toBeVisible();
  const read = page.getByRole("listitem").filter({ hasText: "Mark read / unread" });
  await expect(read.getByRole("button", { name: "Change X for “Mark read / unread”" })).toBeVisible();

  // Use it: M stars now, S does nothing.
  await page.goto("/");
  await page
    .getByRole("navigation", { name: "Library" })
    .getByRole("link", { name: /E2E Gazette/ })
    .click();
  await expect(
    page.getByRole("region", { name: "Entries" }).getByText("First story", { exact: true }),
  ).toBeVisible();
  await page.keyboard.press("j");
  const star = starButton(page);
  await expect(star).toBeVisible();
  const before = await star.getAttribute("aria-pressed");
  await page.keyboard.press("s");
  await page.keyboard.press("m");
  await expect(star).not.toHaveAttribute("aria-pressed", before ?? "false");
  // Put it back for whoever runs next.
  await page.keyboard.press("m");
  await expect(star).toHaveAttribute("aria-pressed", before ?? "false");

  // The help sheet shows the custom key.
  await page.keyboard.press("?");
  const help = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(help.getByText("Star / unstar")).toBeVisible();
  await page.keyboard.press("Escape");

  await page.goto("/settings/shortcuts");
  await page.getByRole("button", { name: "Reset all" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Reset all" }).click();
  await expect(row.getByRole("button", { name: "Change S for “Star / unstar”" })).toBeVisible();
});
