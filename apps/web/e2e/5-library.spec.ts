import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Library management: the feed manager, context menus and undo. Runs after
// the earlier specs (their feeds are reused); works on its own too.
test.describe.configure({ mode: "serial" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

interface Sub {
  id: number;
  feed_id: number;
  url: string;
  title: string;
  folder_id?: number | null;
  unread_count: number;
  last_success_at?: string | null;
}

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  await page.request.post(path, { data: { username: USERNAME, password: PASSWORD } });
}

async function subs(page: Page): Promise<Sub[]> {
  return (await (await page.request.get("/api/v1/library")).json()).subscriptions;
}

/** Subscribes (if needed) and waits until the feed has been fetched. */
async function follow(page: Page, path: string): Promise<Sub> {
  const res = await page.request.post("/api/v1/subscriptions", {
    data: { url: `${BASE}${path}`, view_type: 0 },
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

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("the feed manager moves two feeds into a folder at once", async ({ page }) => {
  // Both Articles: a folder holds one category's feeds.
  const blog = await follow(page, "/blog.xml");
  const photos = await follow(page, "/many.xml");
  const folder = await (await page.request.post("/api/v1/folders", { data: { name: "Bulk e2e" } })).json();

  await page.goto("/");
  await sidebar(page).getByRole("button", { name: "Subscription options" }).click();
  await page.getByRole("menuitem", { name: "Feed manager" }).click();
  const manager = page.getByRole("dialog", { name: "Feed manager" });
  await expect(manager.getByRole("button", { name: "E2E Blog" })).toBeVisible();
  await manager.getByRole("checkbox", { name: "Select E2E Blog" }).check();
  await manager.getByRole("checkbox", { name: "Select E2E Many" }).check();
  await expect(manager.getByText("2 selected")).toBeVisible();
  await manager.getByRole("combobox", { name: "Move to…" }).selectOption({ label: "Bulk e2e" });
  await expect(page.getByText("Moved: 2 feeds")).toBeVisible();

  const after = await subs(page);
  for (const id of [blog.id, photos.id]) expect(after.find((s) => s.id === id)?.folder_id).toBe(folder.id);
  // The folder column shows it too.
  await manager.getByRole("searchbox", { name: "Filter by name, address or folder" }).fill("bulk e2e");
  await expect(manager.getByText("2 of", { exact: false })).toBeVisible();
  // The dialog's own Close (the "Moved" toast, shown inside the dialog,
  // has one too).
  await manager.locator(".dialog-head").getByRole("button", { name: "Close" }).click();
  await expect(manager).toBeHidden();
});

test("a feed's context menu marks it read", async ({ page }) => {
  const gazette = await follow(page, "/feed.xml");
  // Make sure something is unread.
  const entries = await (await page.request.get(`/api/v1/entries?feed_id=${gazette.feed_id}`)).json();
  await page.request.post("/api/v1/entries/state", {
    data: { ids: entries.entries.map((e: { id: number }) => e.id), read: false },
  });
  await expect
    .poll(async () => (await subs(page)).find((s) => s.id === gazette.id)?.unread_count)
    .toBeGreaterThan(0);

  await page.goto("/");
  await sidebar(page)
    .getByRole("link", { name: /E2E Gazette/ })
    .click({ button: "right" });
  const menu = page.getByRole("menu", { name: /E2E Gazette/ });
  await expect(menu).toBeVisible();
  // Keyboard: the first item has focus; Escape closes, the menu key reopens.
  await expect(menu.getByRole("menuitem").first()).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await sidebar(page)
    .getByRole("link", { name: /E2E Gazette/ })
    .click({ button: "right" });
  await menu.getByRole("menuitem", { name: "Mark all as read" }).click();
  await expect(page.getByText(/Marked \d+ as read/)).toBeVisible();
  await expect.poll(async () => (await subs(page)).find((s) => s.id === gazette.id)?.unread_count).toBe(0);
});

test("unsubscribing can be undone", async ({ page }) => {
  const blog = await follow(page, "/blog.xml");
  await page.goto("/");
  await sidebar(page)
    .getByRole("link", { name: /E2E Blog/ })
    .click({ button: "right" });
  await page.getByRole("menuitem", { name: "Unsubscribe" }).click();
  await expect(sidebar(page).getByRole("link", { name: /E2E Blog/ })).toBeHidden();
  expect((await subs(page)).find((s) => s.url === blog.url)).toBeUndefined();

  await page.getByRole("button", { name: /Unsubscribed from E2E Blog/ }).click();
  await expect(page.getByText("Restored")).toBeVisible();
  await expect(sidebar(page).getByRole("link", { name: /E2E Blog/ })).toBeVisible();
  const back = (await subs(page)).find((s) => s.url === blog.url);
  expect(back?.folder_id).toBe(blog.folder_id ?? null);
});
