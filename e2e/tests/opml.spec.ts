import { expect, test } from "@playwright/test";
import { FIX, ready, seed } from "./helpers";

test("import OPML with a preview and keep its nested folders", async ({ page, request }) => {
  const s = seed();
  const xml = await (await request.get(`${FIX}/opml?seed=${s}`)).text();
  await page.goto("/");
  await ready(page);

  await page.getByRole("button", { name: "Import or export OPML" }).click();
  await page.locator("input[type=file]").setInputFiles({ name: "subs.opml", mimeType: "text/x-opml", buffer: Buffer.from(xml) });

  // The preview lists both feeds, ticked.
  await expect(page.getByText(`${s}-one`)).toBeVisible();
  await expect(page.getByText(`${s}-two`)).toBeVisible();
  await page.getByRole("button", { name: "Import 2 feeds" }).click();
  await expect(page.locator(".toast").filter({ hasText: "Imported 2 feeds" })).toBeVisible();

  // Folders are recreated: Outer > Inner > two feeds.
  await expect(page.getByRole("treeitem", { name: new RegExp(`${s} Outer`) }).first()).toBeVisible();
  const tree = await (await request.get("/api/tree")).json();
  const outer = tree.folders.find((n: any) => n.folder.name === `${s} Outer`);
  expect(outer).toBeTruthy();
  const inner = outer.children.find((n: any) => n.folder.name === `${s} Inner`);
  expect(inner).toBeTruthy();
  expect(inner.feeds).toHaveLength(2);
});
