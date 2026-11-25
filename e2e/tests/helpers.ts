import { expect, type APIRequestContext, type Page } from "@playwright/test";

/** The end-to-end account, created by tests/auth.setup.ts on the throwaway server. */
export const ADMIN = { email: "e2e@lumen.test", name: "E2E", password: "e2e-password" };

/** Base URL of the local fixture server (feeds, audio, images). */
export const FIX = `http://127.0.0.1:${process.env.FIXTURES_PORT ?? 8478}`;

/** A unique, alphanumeric prefix for this test's feeds and entries. */
export function seed(): string {
  return "t" + Date.now().toString(36) + Math.floor(Math.random() * 1e6).toString(36);
}

export type View = "articles" | "social" | "pictures" | "videos" | "audio" | "notifications";

export interface Feed {
  id: number;
  title: string | null;
  folder_id: number | null;
}

/** Subscribe through the API (the add-feed dialog has its own test). */
export async function subscribe(
  request: APIRequestContext,
  path: string,
  opts: { view?: View; folderId?: number } = {},
): Promise<Feed> {
  const res = await request.post("/api/feeds", {
    data: { url: FIX + path, view_type: opts.view, folder_id: opts.folderId },
  });
  expect(res.ok(), await res.text()).toBeTruthy();
  return res.json();
}

export async function entries(request: APIRequestContext, query: string) {
  const res = await request.get(`/api/entries?${query}`);
  expect(res.ok()).toBeTruthy();
  return (await res.json()).entries as Array<{ id: number; title: string | null; read_at: number | null; starred_at: number | null }>;
}

/** Put the reader preferences back to their defaults. */
export async function resetUi(request: APIRequestContext) {
  await request.post("/api/settings/ui/reset");
  // Defaults include "welcome tour not shown yet": keep it out of the way.
  const ui = await (await request.get("/api/settings/ui")).json();
  await request.put("/api/settings/ui", { data: { ...ui, onboarded: true } });
}

/** The sidebar tree row for a feed or folder, by its visible name. */
export function treeRow(page: Page, name: string) {
  return page.getByRole("treeitem").filter({ has: page.locator(".row", { hasText: name }) }).locator(".row").first();
}

/** Wait until the app has mounted and loaded its first list. */
export async function ready(page: Page) {
  await expect(page.locator(".app .timeline")).toBeVisible();
  await expect(page.locator(".skeletons")).toHaveCount(0);
}
