import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Drag and drop in the sidebar (features/library/dnd.ts): into a folder,
// to a category's top level, before a row, into another category (ADR
// 0021), and a refused move; folders open and close from their name. Works
// on its own or after the other specs; puts everything back.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

interface Sub {
  id: number;
  url: string;
  folder_id?: number | null;
  sort_order: number;
}
interface Folder {
  id: number;
  parent_id?: number | null;
}

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  await page.request.post(path, { data: { email: EMAIL, password: PASSWORD } });
}

async function library(page: Page): Promise<{ subscriptions: Sub[]; folders: Folder[] }> {
  return (await page.request.get("/api/v1/library")).json();
}

async function follow(page: Page, path: string): Promise<Sub> {
  const res = await page.request.post("/api/v1/subscriptions", {
    data: { url: `${BASE}${path}`, view_type: 0 },
  });
  expect([201, 409]).toContain(res.status());
  const sub = (await library(page)).subscriptions.find((s) => s.url === `${BASE}${path}`);
  expect(sub).toBeTruthy();
  return sub as Sub;
}

async function newFolder(page: Page, name: string, parent: number | null = null): Promise<number> {
  const res = await page.request.post("/api/v1/folders", { data: { name, parent_id: parent, category: 0 } });
  expect(res.ok()).toBe(true);
  return (await res.json()).id;
}

const sidebar = (page: Page) => page.getByRole("navigation", { name: "Library" });
const row = (page: Page, key: string) => sidebar(page).locator(`.tree-row[data-row="${key}"]`);
/** A feed's row inside a folder's list. */
const inFolder = (page: Page, folder: number, sub: number) =>
  row(page, `f${folder}`).locator("xpath=..").locator(`[data-row="s${sub}"]`);

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("a feed drags into a folder and back to the top level", async ({ page }) => {
  const blog = await follow(page, "/blog.xml");
  const folder = await newFolder(page, "DnD into");
  try {
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: null } });
    await page.goto("/");
    await row(page, `s${blog.id}`).dragTo(row(page, `f${folder}`));
    await expect(async () => {
      const s = (await library(page)).subscriptions.find((x) => x.id === blog.id);
      expect(s?.folder_id).toBe(folder);
    }).toPass({ timeout: 10_000 });
    // The folder opened to show it.
    await expect(inFolder(page, folder, blog.id)).toBeVisible();

    // The category's header is its top level.
    const head = sidebar(page).locator('.category-head[data-drop-category="0"]');
    await row(page, `s${blog.id}`).dragTo(head);
    await expect(async () => {
      const s = (await library(page)).subscriptions.find((x) => x.id === blog.id);
      expect(s?.folder_id ?? null).toBeNull();
    }).toPass({ timeout: 10_000 });
  } finally {
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: null } });
    await page.request.delete(`/api/v1/folders/${folder}`);
  }
});

test("a feed dropped on the top of another goes before it", async ({ page }) => {
  const a = await follow(page, "/blog.xml");
  const b = await follow(page, "/feed.xml");
  for (const s of [a, b]) {
    await page.request.patch(`/api/v1/subscriptions/${s.id}`, { data: { folder_id: null } });
  }
  await page.request.patch(`/api/v1/subscriptions/${a.id}`, { data: { sort_order: 10 } });
  await page.request.patch(`/api/v1/subscriptions/${b.id}`, { data: { sort_order: 20 } });
  await page.goto("/");
  const target = row(page, `s${a.id}`);
  await expect(target).toBeVisible();
  await row(page, `s${b.id}`).dragTo(target, { targetPosition: { x: 40, y: 2 } });
  await expect(async () => {
    const subs = (await library(page)).subscriptions;
    const sa = subs.find((x) => x.id === a.id);
    const sb = subs.find((x) => x.id === b.id);
    expect(sb?.sort_order).toBeLessThan(sa?.sort_order ?? 0);
  }).toPass({ timeout: 10_000 });
});

test("a folder doesn't drop into its own subfolder", async ({ page }) => {
  const outer = await newFolder(page, "DnD outer");
  const inner = await newFolder(page, "DnD inner", outer);
  try {
    await page.goto("/");
    await expect(row(page, `f${inner}`)).toBeVisible();
    // Refused here, not by the server: nothing is sent.
    const sent: string[] = [];
    page.on("request", (r) => {
      if (r.method() === "PATCH") sent.push(r.url());
    });
    await row(page, `f${outer}`).dragTo(row(page, `f${inner}`));
    await page.waitForTimeout(500);
    expect(sent).toEqual([]);
    const folders = (await library(page)).folders;
    expect(folders.find((f) => f.id === outer)?.parent_id ?? null).toBeNull();
    expect(folders.find((f) => f.id === inner)?.parent_id).toBe(outer);
  } finally {
    await page.request.delete(`/api/v1/folders/${outer}`);
  }
});

test("a move the server refuses goes back, with the error", async ({ page }) => {
  const blog = await follow(page, "/blog.xml");
  const folder = await newFolder(page, "DnD refused");
  try {
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: null } });
    await page.route("**/api/v1/subscriptions/bulk", (route) =>
      route.fulfill({ status: 422, json: { error: "invalid", message: "not today" } }),
    );
    await page.goto("/");
    await row(page, `s${blog.id}`).dragTo(row(page, `f${folder}`));
    await expect(page.locator(".toast.error")).toBeVisible();
    // Back at the top level, not inside the folder.
    await expect(inFolder(page, folder, blog.id)).toHaveCount(0);
    await expect(row(page, `s${blog.id}`)).toBeVisible();
    const s = (await library(page)).subscriptions.find((x) => x.id === blog.id);
    expect(s?.folder_id ?? null).toBeNull();
  } finally {
    await page.unroute("**/api/v1/subscriptions/bulk");
    await page.request.delete(`/api/v1/folders/${folder}`);
  }
});

test("a folder opens and closes from its name; its icon follows", async ({ page }) => {
  const blog = await follow(page, "/blog.xml");
  const folder = await newFolder(page, "Click me");
  try {
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: folder } });
    await page.goto("/");
    const name = row(page, `f${folder}`).getByRole("link", { name: /Click me/ });
    // No chevron on folders.
    await expect(row(page, `f${folder}`).locator(".twisty")).toHaveCount(0);
    // Closed first, so the first click opens it and shows its entries.
    if ((await name.getAttribute("aria-expanded")) === "true") {
      await name.click();
      await name.click();
    }
    await expect(name).toHaveAttribute("aria-expanded", "false");
    await name.click();
    await expect(page).toHaveURL(new RegExp(`/folder/${folder}$`));
    await expect(name).toHaveAttribute("aria-expanded", "true");
    await expect(inFolder(page, folder, blog.id)).toBeVisible();
    // Again, while its entries show: it closes, and the list stays.
    await name.click();
    await expect(name).toHaveAttribute("aria-expanded", "false");
    await expect(inFolder(page, folder, blog.id)).toHaveCount(0);
    await expect(page).toHaveURL(new RegExp(`/folder/${folder}$`));
  } finally {
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: null } });
    await page.request.delete(`/api/v1/folders/${folder}`);
  }
});

test("a feed and a folder drag into another category, and Undo puts them back", async ({ page }) => {
  // Every group on screen at once: a test drag doesn't scroll the sidebar
  // (a person's does, at its edge).
  await page.setViewportSize({ width: 1280, height: 2000 });
  const blog = await follow(page, "/blog.xml");
  const folder = await newFolder(page, "Crossing");
  const res = await page.request.post("/api/v1/folders", { data: { name: "Video shelf", category: 3 } });
  const videos: number = (await res.json()).id;
  const state = async () => {
    const lib = (await library(page)) as unknown as {
      subscriptions: { id: number; folder_id?: number | null; view_type: number }[];
      folders: { id: number; parent_id?: number | null; category: number }[];
    };
    return {
      sub: lib.subscriptions.find((x) => x.id === blog.id),
      folder: lib.folders.find((f) => f.id === folder),
    };
  };
  const toast = page.locator(".toast", { hasText: "Moved to Videos" });
  try {
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: null } });
    await page.goto("/");

    // A feed into a Videos folder: now a video feed in that folder.
    await row(page, `s${blog.id}`).dragTo(row(page, `f${videos}`));
    await expect(async () => {
      const { sub } = await state();
      expect([sub?.folder_id, sub?.view_type]).toEqual([videos, 3]);
    }).toPass({ timeout: 10_000 });
    await expect(toast).toBeVisible();
    await toast.locator(".toast-body").click();
    await expect(async () => {
      const { sub } = await state();
      expect([sub?.folder_id ?? null, sub?.view_type]).toEqual([null, 0]);
    }).toPass({ timeout: 10_000 });

    // A folder with a feed inside onto the Videos header: both become videos.
    await expect(toast).toHaveCount(0);
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: folder } });
    await page.reload();
    const head = sidebar(page).locator('.category-head[data-drop-category="3"]');
    await row(page, `f${folder}`).dragTo(head);
    await expect(async () => {
      const { sub, folder: f } = await state();
      expect([f?.category, f?.parent_id ?? null, sub?.view_type, sub?.folder_id]).toEqual([
        3,
        null,
        3,
        folder,
      ]);
    }).toPass({ timeout: 10_000 });
    // ⌘Z / Ctrl+Z undoes it too (once it is offered).
    await expect(toast).toBeVisible();
    await page.keyboard.press(process.platform === "darwin" ? "Meta+z" : "Control+z");
    await expect(async () => {
      const { sub, folder: f } = await state();
      expect([f?.category, sub?.view_type]).toEqual([0, 0]);
    }).toPass({ timeout: 10_000 });
  } finally {
    await page.request.patch(`/api/v1/subscriptions/${blog.id}`, { data: { folder_id: null, view_type: 0 } });
    await page.request.delete(`/api/v1/folders/${folder}`);
    await page.request.delete(`/api/v1/folders/${videos}`);
  }
});
