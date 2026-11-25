import { expect, test } from "@playwright/test";
import { FIX, ready, seed } from "./helpers";

test("notification channels: add a webhook channel and send a test", async ({ page, request }) => {
  const s = seed();
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+,");
  await page.locator(".settings-tab", { hasText: "Notifications" }).click();
  await page.getByRole("button", { name: "+ Add" }).click();
  await page.locator(".channel-form select").selectOption("webhook");
  await page.locator(".channel-form label", { hasText: "Name" }).locator("input").fill(`${s} hook`);
  await page.locator(".channel-form label", { hasText: "URL" }).locator("input").fill(`${FIX}/hook/${s}`);
  await page.locator(".channel-form label", { hasText: "Secret header" }).locator("input").fill("hunter2");
  await page.getByRole("button", { name: "Save channel" }).click();

  const row = page.locator(".channel", { hasText: `${s} hook` });
  await expect(row).toBeVisible();
  await row.getByRole("button", { name: "Send test" }).click();
  await expect(page.locator(".toast", { hasText: "Test sent" })).toBeVisible();

  const got = await (await request.get(`${FIX}/hook/${s}`)).json();
  expect(JSON.parse(got.body).title).toBe("Lumen test notification");
  expect(got.headers["x-lumen-secret"]).toBe("hunter2");
  // The secret is never sent back to the browser.
  const channels = await (await request.get("/api/notification-channels")).json();
  const mine = channels.find((c: any) => c.name === `${s} hook`);
  expect(mine.has_secret).toBe(true);
  expect(JSON.stringify(mine)).not.toContain("hunter2");
  await request.delete(`/api/notification-channels/${mine.id}`);
});
