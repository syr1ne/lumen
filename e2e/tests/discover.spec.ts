import { expect, test } from "@playwright/test";
import { FIX, ready, seed } from "./helpers";

test("page to feed: preview selectors and follow the page", async ({ page }) => {
  const s = seed();
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+k");
  await page.keyboard.type("discover feeds");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Discover" });
  await dialog.getByRole("tab", { name: "Page to feed" }).click();
  await dialog.getByLabel("Page address").fill(`${FIX}/listing?seed=${s}`);
  const grid = dialog.locator(".scrape-grid");
  await grid.locator("label", { hasText: "Each item" }).locator("input").fill("li.item");
  await grid.locator("label", { hasText: /^Title$/ }).locator("input").fill("a");
  await grid.locator("label", { hasText: /^Link$/ }).locator("input").fill("a");
  await dialog.getByRole("button", { name: "Preview" }).click();
  await expect(dialog.locator(".test-result")).toContainText("Found 3 items");
  await dialog.getByRole("button", { name: "Follow this page" }).click();
  await expect(page).toHaveURL(/\/feed\/\d+$/);
  await expect(page.locator(".entry-row")).toHaveCount(3);
  await expect(page.locator(".entry-row", { hasText: `${s} listed 1` })).toBeVisible();
});
