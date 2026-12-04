import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// The reader's extras (batch B3): copy link, find in the article, the table
// of contents and quick look. Runs after 1-reader.spec.ts (which creates the
// account); works on its own too.
test.describe.configure({ mode: "serial" });
test.use({ permissions: ["clipboard-read", "clipboard-write"] });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;
const mod = process.platform === "darwin" ? "Meta" : "Control";

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  if (meta.setup_required) {
    await page.request.post("/api/v1/auth/signup", { data: { username: USERNAME, password: PASSWORD } });
  } else {
    await page.request.post("/api/v1/auth/login", { data: { username: USERNAME, password: PASSWORD } });
  }
}

/** Follows the docs feed (once) and returns its feed id. */
async function followDocs(page: Page): Promise<number> {
  const url = `${BASE}/docs.xml`;
  const res = await page.request.post("/api/v1/subscriptions", { data: { url, view_type: 0 } });
  expect([201, 409]).toContain(res.status());
  let feedId = 0;
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    const sub = lib.subscriptions.find((s: { url: string }) => s.url === url);
    expect(sub?.last_success_at).toBeTruthy();
    feedId = sub.feed_id;
  }).toPass({ timeout: 20_000 });
  return feedId;
}

/** Opens the docs feed and its long guide in the reader. */
async function openGuide(page: Page) {
  const feedId = await followDocs(page);
  await page.goto(`/feed/${feedId}`);
  await page.getByRole("region", { name: "Entries" }).getByText("A guide with code", { exact: true }).click();
  const reader = page.getByRole("region", { name: "Reader" });
  await expect(reader.getByRole("heading", { name: "A guide with code" })).toBeVisible();
  return reader;
}

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("article extras: breadcrumb, tags, attachments, code colours", async ({ page }) => {
  const reader = await openGuide(page);
  const source = reader.getByRole("navigation", { name: "Source" });
  await expect(source.getByRole("link", { name: "E2E Docs" })).toBeVisible();
  await expect(source.getByText("127.0.0.1")).toBeVisible();
  await expect(reader.getByRole("list", { name: "Categories" }).getByText("Guides")).toBeVisible();
  const files = reader.getByRole("region", { name: "Attachments" });
  await expect(files.getByText("manual.pdf")).toBeVisible();
  await expect(files.getByText("application/pdf · 2.0 MB")).toBeVisible();
  await expect(reader.locator("pre .tok-k").first()).toHaveText("const");
  // The breadcrumb opens the feed.
  await source.getByRole("link", { name: "E2E Docs" }).click();
  await expect(page).toHaveURL(/\/feed\/\d+$/);
});

test("copy link puts the entry's address on the clipboard", async ({ page }) => {
  await openGuide(page);
  await page.keyboard.press("c");
  await expect(page.getByText("Link copied")).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(`${BASE}/guide`);
});

test("find in the article counts and steps through matches", async ({ page }) => {
  const reader = await openGuide(page);
  // The reader takes the keyboard when clicked.
  await reader.getByRole("heading", { name: "A guide with code" }).click();
  await page.keyboard.press(`${mod}+f`);
  const input = reader.getByRole("searchbox", { name: "Find in the article" });
  await expect(input).toBeFocused();
  await input.fill("needle");
  await expect(reader.getByText("1 of 3")).toBeVisible();
  await input.press("Enter");
  await expect(reader.getByText("2 of 3")).toBeVisible();
  await input.press("Shift+Enter");
  await input.press("Shift+Enter");
  await expect(reader.getByText("3 of 3")).toBeVisible();
  await input.fill("nothing like this");
  await expect(reader.getByText("No matches")).toBeVisible();
  await input.press("Escape");
  await expect(input).toBeHidden();
});

test("the table of contents jumps to a heading", async ({ page }) => {
  const reader = await openGuide(page);
  const toc = reader.getByRole("navigation", { name: "Contents" });
  await toc.getByRole("button", { name: /Contents/ }).click();
  await toc.getByRole("link", { name: "Third part" }).click();
  await expect(reader.getByRole("heading", { name: "Third part" })).toBeInViewport();
  // The list closes after the jump; the bar names the section.
  await expect(toc.getByRole("link", { name: "Third part" })).toBeHidden();
  await expect(toc.getByRole("button", { name: /Third part/ })).toBeVisible();
});

test("quick look previews an entry from the list without opening it", async ({ page }) => {
  const feedId = await followDocs(page);
  await page.goto(`/feed/${feedId}`);
  const list = page.getByRole("region", { name: "Entries" });
  await list.getByText("A short note", { exact: true }).hover();
  await page.keyboard.press("p");
  const look = page.getByRole("dialog", { name: "Quick look" });
  await expect(look.getByRole("heading", { name: "A short note" })).toBeVisible();
  await expect(look.getByText("Just a short note.")).toBeVisible();
  expect(page.url()).not.toContain("entry=");
  // ← / → step through the list.
  await page.keyboard.press("ArrowLeft");
  await expect(look.getByRole("heading", { name: "A guide with code" })).toBeVisible();
  await page.keyboard.press("p");
  await expect(look).toBeHidden();
  // The row's eye button does the same; "Open in the reader" opens it.
  const row = list.locator(".entry-row-wrap", { hasText: "A short note" });
  await row.hover();
  await row.getByRole("button", { name: "Quick look" }).click();
  await look.getByRole("button", { name: "Open in the reader" }).click();
  await expect(look).toBeHidden();
  await expect(
    page.getByRole("region", { name: "Reader" }).getByRole("heading", { name: "A short note" }),
  ).toBeVisible();
});

test("marking the open entry unread sticks, and starring keeps the scroll position", async ({ page }) => {
  const reader = await openGuide(page);
  // Opening marked it read; marking it unread must not be undone by the refetch.
  await reader.getByRole("button", { name: "Mark as unread" }).click();
  await expect(reader.getByRole("button", { name: "Mark as read" })).toBeVisible();
  await page.waitForTimeout(1500);
  await expect(reader.getByRole("button", { name: "Mark as read" })).toBeVisible();

  // Starring refetches the entry: the article stays where it was.
  const scroller = reader.locator(".reader-scroll");
  await scroller.evaluate((el) => el.scrollTo({ top: 400 }));
  await reader.getByRole("button", { name: "Star", exact: true }).click();
  await expect(reader.getByRole("button", { name: "Remove star" })).toBeVisible();
  await page.waitForTimeout(800);
  expect(await scroller.evaluate((el) => el.scrollTop)).toBeGreaterThan(300);
  await reader.getByRole("button", { name: "Remove star" }).click();
});
