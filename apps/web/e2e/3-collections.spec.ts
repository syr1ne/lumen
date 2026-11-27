import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Rules, smart folders and shared lists. Runs after 1-reader.spec.ts and
// 2-views.spec.ts (their feeds are reused); signs in on its own.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const GAZETTE = `http://127.0.0.1:${FEED_PORT}/feed.xml`;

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

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("a rule hides matching entries, and the reader can show one again", async ({ page }) => {
  const lib = await (await page.request.get("/api/v1/library")).json();
  const feed = lib.subscriptions.find((s: { url: string }) => s.url === GAZETTE).feed_id;
  const before = await (await page.request.get(`/api/v1/entries?feed_id=${feed}&limit=50`)).json();
  const second = before.entries.find((e: { title: string }) => e.title === "Second story").id;

  await page.goto("/settings/rules");
  await page.getByRole("button", { name: "New rule" }).click();
  await page.getByLabel("Name").fill("Hide second stories");
  // Typed key by key: the field must keep focus between keystrokes.
  await page.getByLabel("Value").pressSequentially("Second");
  await expect(page.getByLabel("Value")).toHaveValue("Second");
  await page.getByLabel("Hide from my lists").check();
  await page.getByRole("button", { name: "Save" }).click();
  await page.getByRole("button", { name: "Edit" }).first().click();
  await page.getByRole("button", { name: "Run on existing entries" }).click();
  await expect(page.getByText(/; 1 matched/)).toBeVisible();

  await page.goto("/");
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("First story", { exact: true })).toBeVisible();
  await expect(list.getByText("Second story", { exact: true })).toBeHidden();

  // A hidden entry still opens by id, and can be shown again.
  await page.goto(`/?entry=${second}`);
  const reader = page.getByRole("region", { name: "Reader" });
  await expect(reader.getByText("A rule hid this entry from your lists.")).toBeVisible();
  await reader.getByRole("button", { name: "Show it again" }).click();
  await expect(reader.getByText("A rule hid this entry from your lists.")).toBeHidden();
  await page.goto("/");
  await expect(list.getByText("Second story", { exact: true })).toBeVisible();

  await page.goto("/settings/rules");
  await page.getByRole("button", { name: "Edit" }).first().click();
  await page.getByRole("button", { name: "Delete" }).click();
  // The app asks in its own dialog (the macOS web view has no confirm()).
  const ask = page.getByRole("dialog", { name: "Are you sure?" });
  await expect(ask.getByText("Delete the rule Hide second stories?")).toBeVisible();
  await ask.getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("Hide second stories")).toBeHidden();
});

test("a smart folder shows what matches", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "New smart folder" }).click();
  const dialog = page.getByRole("dialog", { name: "New smart folder" });
  await dialog.getByLabel("Name").fill("Stories");
  await dialog.getByLabel("Value").fill("story");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(page).toHaveURL(/\/smart\/\d+/);
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("First story", { exact: true })).toBeVisible();
  await expect(list.getByText("A long read", { exact: true })).toBeHidden();
  await expect(page.getByRole("heading", { name: "Stories" })).toBeVisible();
});

test("a public list is readable without signing in", async ({ page, browser }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "New list" }).click();
  const dialog = page.getByRole("dialog", { name: "New list" });
  await dialog.getByLabel("Title").fill("My picks");
  await dialog.getByLabel("E2E Gazette").check();
  await dialog.getByLabel("Share publicly with a link").check();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(page).toHaveURL(/\/list\/\d+/);
  await expect(
    page.getByRole("region", { name: "Entries" }).getByText("First story", { exact: true }),
  ).toBeVisible();

  const lib = await (await page.request.get("/api/v1/library")).json();
  const list = lib.lists.find((l: { title: string }) => l.title === "My picks");
  expect(list.is_public).toBe(true);

  // A stranger: a fresh browser with no session.
  const stranger = await browser.newContext();
  const other = await stranger.newPage();
  await other.goto(`/l/${list.share_slug}`);
  await expect(other.getByRole("heading", { name: "My picks" })).toBeVisible();
  await expect(other.getByText("First story", { exact: true })).toBeVisible();
  await expect(other.getByRole("link", { name: "Sign in to follow them here" })).toBeVisible();
  const rss = await other.request.get(`/api/v1/public/lists/${list.share_slug}/feed.xml`);
  expect(rss.ok()).toBe(true);
  expect(await rss.text()).toContain("<rss");
  // Unknown links say so, without revealing anything.
  await other.goto("/l/not-a-real-link-at-all");
  await expect(other.getByText("This list isn't shared, or the link changed.")).toBeVisible();
  await stranger.close();
});
