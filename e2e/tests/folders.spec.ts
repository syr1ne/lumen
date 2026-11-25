import { expect, test } from "@playwright/test";
import { ready, seed, subscribe, treeRow } from "./helpers";

async function newFolder(page: import("@playwright/test").Page, name: string) {
  await page.getByRole("button", { name: "New folder" }).click();
  const input = page.getByLabel("New name");
  await expect(input).toBeVisible();
  await input.fill(name);
  await input.press("Enter");
  await expect(treeRow(page, name)).toBeVisible();
}

/** Drop onto the middle of a row ("into" a folder). */
async function dropInto(page: import("@playwright/test").Page, source: string, target: string) {
  const to = treeRow(page, target);
  const box = await to.boundingBox();
  await treeRow(page, source).dragTo(to, { targetPosition: { x: 60, y: box!.height / 2 } });
}

test("build nested folders by drag and drop", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/articles.xml?seed=${s}&n=4`);
  await page.goto("/");
  await ready(page);

  await newFolder(page, `${s} Outer`);
  await newFolder(page, `${s} Inner`);

  await dropInto(page, `${s} Inner`, `${s} Outer`);
  await expect(page.getByRole("treeitem", { name: new RegExp(`${s} Inner`) }).first()).toHaveAttribute("aria-level", "2");

  await dropInto(page, `${s} Articles`, `${s} Inner`);
  await expect(page.getByRole("treeitem", { name: new RegExp(`${s} Articles`) }).first()).toHaveAttribute("aria-level", "3");

  // Unread counts roll up to the outer folder.
  await expect(treeRow(page, `${s} Outer`).locator(".count")).toHaveText("4");

  // The server has the same structure.
  const tree = await (await request.get("/api/tree")).json();
  const flat: Array<{ folder: { id: number; name: string; parent_id: number | null } }> = [];
  const walk = (nodes: any[]) => nodes.forEach((n) => { flat.push(n); walk(n.children ?? []); });
  walk(tree.folders);
  const outer = flat.find((n) => n.folder.name === `${s} Outer`)!.folder;
  const inner = flat.find((n) => n.folder.name === `${s} Inner`)!.folder;
  expect(inner.parent_id).toBe(outer.id);
  const f = await (await request.get(`/api/feeds/${feed.id}`)).json();
  expect(f.folder_id).toBe(inner.id);

  // Opening the outer folder lists the nested feed's entries.
  await treeRow(page, `${s} Outer`).click();
  await expect(page.locator(".entry-row")).toHaveCount(4);
});

test("unsubscribe can be undone with ⌘Z", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/articles.xml?seed=${s}&n=2`);
  await page.goto("/");
  await ready(page);
  await treeRow(page, `${s} Articles`).click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Unsubscribe/ }).click();
  await expect(treeRow(page, `${s} Articles`)).toHaveCount(0);
  await page.locator(".timeline .pane-title").click();
  await page.keyboard.press("ControlOrMeta+z");
  await expect(treeRow(page, `${s} Articles`)).toBeVisible();
  // Past the 6-second undo window the feed is still subscribed.
  await page.waitForTimeout(6500);
  const f = await (await request.get(`/api/feeds/${feed.id}`)).json();
  expect(f.unsubscribed_at).toBeNull();
});
