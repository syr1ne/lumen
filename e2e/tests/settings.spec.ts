import { expect, test } from "@playwright/test";
import { ready, resetUi } from "./helpers";

test.afterEach(async ({ request }) => resetUi(request));

test("reader preferences are saved on the server", async ({ page, request }) => {
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+,");
  const toggle = page.locator("label.setting", { hasText: "Group by date" }).locator("input");
  await expect(toggle).not.toBeChecked();
  await toggle.check();
  // Reload straight away: the pending save must still reach the server.
  await page.reload();
  await expect.poll(async () => (await (await request.get("/api/settings/ui")).json()).group_by_date).toBe(true);
});

test("view tabs can be hidden and reordered", async ({ page }) => {
  await page.goto("/");
  await ready(page);
  const tabs = page.locator(".views [role=tab]");
  await expect(tabs).toHaveCount(6);
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByRole("tab", { name: "Appearance" }).click();
  await page.getByRole("switch", { name: "Show Notifications" }).uncheck();
  await expect(tabs).toHaveCount(5);
  await page.getByRole("button", { name: "Move Audio up" }).click();
  await page.keyboard.press("Escape");
  // Audio now sits before Videos, and the number keys follow the new order.
  await expect(tabs.nth(3)).toHaveAttribute("title", /^Audio/);
  await page.locator(".timeline .pane-title").click();
  await page.keyboard.press("4");
  await expect(page).toHaveURL(/\/audio$/);
});
