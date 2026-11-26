import { expect, test } from "@playwright/test";
import { FIX, entries, ready, seed, treeRow } from "./helpers";

test("add a feed, read an entry, star it and find it with search", async ({ page, request }) => {
  const s = seed();
  await page.goto("/");
  await ready(page);

  // Subscribe through the dialog: find → preview → follow.
  await page.getByRole("button", { name: "Add feed" }).click();
  await page.getByLabel("Feed or site address").fill(`${FIX}/articles.xml?seed=${s}&n=5`);
  await page.getByRole("button", { name: "Find" }).click();
  await expect(page.getByRole("heading", { name: `${s} Articles` })).toBeVisible();
  await page.getByRole("button", { name: "Follow" }).click();

  // The feed shows up in the sidebar with five unread entries.
  const row = treeRow(page, `${s} Articles`);
  await expect(row).toBeVisible();
  await row.click();
  await expect(page).toHaveURL(/\/articles\/feed\/\d+$/);
  const list = page.locator(".entry-row");
  await expect(list).toHaveCount(5);

  // Open the first entry: the reader shows it and it becomes read.
  await list.filter({ hasText: `${s} article 1` }).click();
  await expect(page.locator(".article-title")).toHaveText(`${s} article 1`);
  await expect(page.locator(".prose")).toContainText(`quokka${s}`);
  await expect(page).toHaveURL(/\/entry\/\d+$/);
  await expect(list.filter({ hasText: `${s} article 1` })).toHaveClass(/\bread\b/);

  // Star it with the keyboard and find it under Starred.
  await page.keyboard.press("s");
  await expect(page.locator(".reader-bar [title='Star (S)']")).toHaveAttribute("aria-pressed", "true");
  await page.locator(".collections").getByText("Starred", { exact: true }).click();
  await expect(page.locator(".entry-row", { hasText: `${s} article 1` })).toBeVisible();

  // j/k move through the list.
  await treeRow(page, `${s} Articles`).click();
  await page.locator(".timeline .pane-title").click();
  await page.keyboard.press("j");
  await expect(page.locator(".article-title")).toHaveText(`${s} article 1`);
  await page.keyboard.press("j");
  await expect(page.locator(".article-title")).toHaveText(`${s} article 2`);

  // Full-text search of the open feed highlights matches.
  await page.locator("#search").fill(`quokka${s}`);
  await page.locator("#search").press("Enter");
  await expect(page).toHaveURL(new RegExp(`/articles/feed/\\d+/search/quokka${s}$`));
  await expect(page.locator(".entry-row")).toHaveCount(5);
  await expect(page.locator(".entry-excerpt mark").first()).toBeVisible();

  // The server agrees.
  const starred = await entries(request, "filter=starred");
  expect(starred.some((e) => e.title === `${s} article 1`)).toBeTruthy();
});

test("deep links open the list and the entry", async ({ page, request }) => {
  const s = seed();
  const res = await request.post("/api/feeds", { data: { url: `${FIX}/articles.xml?seed=${s}&n=3` } });
  const feed = await res.json();
  const [first] = await entries(request, `feed_id=${feed.id}`);
  await page.goto(`/articles/feed/${feed.id}/entry/${first.id}`);
  await expect(page.locator(".pane-title")).toHaveText(`${s} Articles`);
  await expect(page.locator(".article-title")).toHaveText(first.title!);
});
