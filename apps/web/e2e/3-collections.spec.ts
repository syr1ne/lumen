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
  // New rules start as "mark as read"; this one only hides.
  await page.getByLabel("Mark as read").uncheck();
  await page.getByLabel("Hide from my lists").check();
  await page.getByRole("button", { name: "Save" }).click();
  await page.getByRole("button", { name: "Edit Hide second stories" }).click();
  await page.getByRole("button", { name: "Run on existing entries" }).click();
  // It asks first: changes to old entries can't be undone in one step.
  const run = page.getByRole("dialog", { name: "Are you sure?" });
  await expect(run.getByText(/newest 5,000 entries/)).toBeVisible();
  await run.getByRole("button", { name: "Run on existing entries" }).click();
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
  await page.getByRole("button", { name: "Edit Hide second stories" }).click();
  await page.getByRole("button", { name: "Delete" }).click();
  // The app asks in its own dialog (the macOS web view has no confirm()).
  const ask = page.getByRole("dialog", { name: "Are you sure?" });
  await expect(ask.getByText("Delete the rule Hide second stories?")).toBeVisible();
  await ask.getByRole("button", { name: "Delete" }).click();
  await expect(page.getByRole("button", { name: "Edit Hide second stories" })).toBeHidden();
});

test("a rule's inputs follow its fields, and it previews what it matches", async ({ page }) => {
  await page.goto("/settings/rules");
  await page.getByRole("button", { name: "New rule" }).click();
  await page.getByLabel("Name").fill("Stories");
  const field = page.getByLabel("Field");
  const op = page.getByLabel("Comparison");
  const value = page.getByLabel("Value");

  // A view is picked from a list, with only "is" and "isn't".
  await field.selectOption({ label: "View" });
  await expect(op.locator("option")).toHaveText(["is", "isn't"]);
  await expect(value.locator("option", { hasText: "Pictures" })).toHaveCount(1);
  // A status takes only "is".
  await field.selectOption({ label: "Status (read, unread, starred)" });
  await expect(op).toBeDisabled();
  await expect(value).toHaveValue("unread");
  // Counts take numbers.
  await field.selectOption({ label: "Number of pictures" });
  await expect(value).toHaveAttribute("type", "number");
  await expect(op.locator("option")).toHaveCount(4);

  // Text: the preview counts matches among recent entries as you type.
  await field.selectOption({ label: "Title" });
  await expect(op.locator("option")).toHaveCount(5);
  // "is" carried over from the number; "contains" is what we want here.
  await expect(op).toHaveValue("eq");
  await op.selectOption({ label: "contains" });
  await value.pressSequentially("story");
  await expect(value).toHaveValue("story");
  const preview = page.getByTestId("rule-preview");
  await expect(preview).toContainText(/Matches [1-9]\d* of the last \d+ entries\./);
  await expect(preview.getByText("First story")).toBeVisible();

  // A broken pattern is explained next to its row before saving.
  await op.selectOption({ label: "matches the pattern (regex)" });
  await value.fill("(story");
  await expect(page.locator(".condition-problem")).toContainText("invalid regex");
  await value.fill("(?i)STORY");
  await expect(page.locator(".condition-problem")).toBeHidden();
  await expect(preview).toContainText(/Matches [1-9]/);

  // Leaving with unsaved changes asks first.
  await page.getByRole("button", { name: "Cancel" }).click();
  const ask = page.getByRole("dialog", { name: "Are you sure?" });
  await expect(ask.getByText("Discard your unsaved changes to this rule?")).toBeVisible();
  await ask.getByRole("button", { name: "Discard" }).click();
  await expect(page.getByRole("button", { name: "New rule" })).toBeVisible();
});

test("a smart folder shows what matches", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "New smart folder" }).click();
  const dialog = page.getByRole("dialog", { name: "New smart folder" });
  await dialog.getByLabel("Name").fill("Stories");
  // Words and conditions together: stories, but not the second one.
  await dialog.getByLabel("Search words").fill("story -second");
  await dialog.getByLabel("that are unread").uncheck();
  await dialog.getByLabel("Value").fill("story");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(page).toHaveURL(/\/smart\/\d+/);
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("First story", { exact: true })).toBeVisible();
  await expect(list.getByText("A long read", { exact: true })).toBeHidden();
  await expect(list.getByText("Second story", { exact: true })).toBeHidden();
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

test("a list can have its own address, readable signed out with its JSON Feed", async ({ page, browser }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "New list" }).click();
  const dialog = page.getByRole("dialog", { name: "New list" });
  await dialog.getByLabel("Title").fill("Morning picks");
  await dialog.getByLabel("E2E Gazette").check();
  await dialog.getByLabel("Share publicly with a link").check();
  const address = dialog.getByLabel("Your own address");
  // Reserved words and bad shapes are explained as you type.
  await address.fill("admin");
  await expect(dialog.getByText("That address is reserved. Choose another.")).toBeVisible();
  await address.fill("Morning-Picks");
  await expect(dialog.getByTestId("address-preview")).toContainText("/l/morning-picks");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(page).toHaveURL(/\/list\/\d+/);
  const lib = await (await page.request.get("/api/v1/library")).json();
  const list = lib.lists.find((l: { title: string }) => l.title === "Morning picks");
  expect(list.custom_slug).toBe("morning-picks");

  // A stranger reads it at the chosen address, and at the random link.
  const stranger = await browser.newContext();
  const other = await stranger.newPage();
  await other.goto("/l/morning-picks");
  await expect(other.getByRole("heading", { name: "Morning picks" })).toBeVisible();
  await expect(other.getByText("First story", { exact: true })).toBeVisible();
  await expect(other.getByRole("link", { name: "JSON Feed" })).toHaveAttribute(
    "href",
    "/api/v1/public/lists/morning-picks/feed.json",
  );
  // The short address of its JSON Feed redirects to the file.
  const json = await other.request.get("/l/morning-picks/feed.json");
  expect(json.ok()).toBe(true);
  expect(json.headers()["content-type"]).toContain("application/feed+json");
  const feed = await json.json();
  expect(feed.version).toBe("https://jsonfeed.org/version/1.1");
  expect(feed.title).toBe("Morning picks");
  expect(feed.items.map((i: { title: string }) => i.title)).toContain("First story");
  await other.goto(`/l/${list.share_slug}`);
  await expect(other.getByRole("heading", { name: "Morning picks" })).toBeVisible();

  // Changing the address asks first, and the old one stops working.
  await page.getByRole("button", { name: "Edit Morning picks" }).click();
  const edit = page.getByRole("dialog", { name: "List" });
  await edit.getByLabel("Your own address").fill("evening-picks");
  await edit.getByRole("button", { name: "Save" }).click();
  const ask = page.getByRole("dialog", { name: "Are you sure?" });
  await expect(ask.getByText(/stops working at once/)).toBeVisible();
  await ask.getByRole("button", { name: "Change address" }).click();
  await expect(edit).toBeHidden();
  expect((await other.request.get("/api/v1/public/lists/morning-picks")).status()).toBe(404);
  await other.goto("/l/evening-picks");
  await expect(other.getByRole("heading", { name: "Morning picks" })).toBeVisible();
  await stranger.close();
});
