import { expect, test } from "@playwright/test";
import { ready, resetUi, seed, subscribe, treeRow } from "./helpers";

test.afterEach(async ({ request }) => resetUi(request));

test("spotlight highlights matching words in the list and the reader", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}&n=2`);
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+,");
  await page.locator(".settings-tab", { hasText: "Appearance" }).click();
  const section = page.locator(".settings-section", { hasText: "Spotlight" });
  await section.getByRole("button", { name: "+ Add" }).click();
  const pattern = section.getByLabel("Pattern");
  await pattern.fill(`quokka${s}`);
  await pattern.press("Tab");
  await expect.poll(async () => (await (await request.get("/api/settings/ui")).json()).spotlights?.[0]?.pattern).toBe(`quokka${s}`);
  await page.keyboard.press("Escape");

  await treeRow(page, `${s} Articles`).click();
  await expect(page.locator(".entry-excerpt mark.spot").first()).toHaveText(`quokka${s}`);
  await page.locator(".entry-row").first().click();
  await expect(page.locator(".prose mark.spot").first()).toHaveText(`quokka${s}`);
});

test("feed manager: filter, select and move feeds in bulk", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}a&n=1`);
  await subscribe(request, `/articles.xml?seed=${s}b&n=1`);
  const folder = await (await request.post("/api/folders", { data: { name: `${s} Box` } })).json();
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+k");
  await page.keyboard.type("feed manager");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Feed manager" });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Filter feeds").fill(s);
  await expect(dialog.locator("tbody tr")).toHaveCount(2);
  await dialog.getByLabel("Select all shown").check();
  await expect(dialog.locator(".fm-bulk")).toContainText("2 selected");
  await dialog.getByLabel("Move to folder").selectOption(String(folder.id));
  await expect(page.locator(".toast", { hasText: "Moved: 2 feeds" })).toBeVisible();
  await expect(dialog.locator("tbody tr").first()).toContainText(`${s} Box`);
  const tree = await (await request.get("/api/tree")).json();
  const box = tree.folders.find((n: any) => n.folder.id === folder.id);
  expect(box.feeds).toHaveLength(2);
});
