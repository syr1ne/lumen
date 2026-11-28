import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Rules. Runs after 1-reader.spec.ts and 2-views.spec.ts (their feeds are
// reused); signs in on its own.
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

  // A category is picked from a list, with only "is" and "isn't".
  await field.selectOption({ label: "Category" });
  await expect(op.locator("option")).toHaveText(["is", "isn't"]);
  await expect(value.locator("option", { hasText: "Pictures" })).toHaveCount(1);
  // A status takes only "is".
  await field.selectOption({ label: "Status (read, unread, starred)" });
  await expect(op).toBeDisabled();
  await expect(value).toHaveValue("unread");
  // Counts take numbers.
  await field.selectOption({ label: "Number of pictures" });
  // A text field with a number keyboard: a number field would read "10s"
  // back as empty and the row would be dropped instead of flagged.
  await expect(value).toHaveAttribute("inputmode", "decimal");
  await value.fill("10s");
  await expect(page.getByText("Enter a number.")).toBeVisible();
  await value.fill("");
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
