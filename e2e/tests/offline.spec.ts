import { expect, test } from "@playwright/test";
import { entries, ready, seed, subscribe } from "./helpers";

test("recent lists stay readable offline and read changes are sent later", async ({ page, context, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/articles.xml?seed=${s}&n=3`);
  const list = await entries(request, `feed_id=${feed.id}`);
  const url = `/articles/feed/${feed.id}`;

  // First visit installs the service worker; the second goes through it.
  await page.goto(url);
  await ready(page);
  await page.waitForFunction(() => navigator.serviceWorker?.controller != null, undefined, { timeout: 15_000 }).catch(async () => {
    await page.reload();
    await page.waitForFunction(() => navigator.serviceWorker?.controller != null);
  });
  await page.reload();
  await ready(page);
  await expect(page.locator(".entry-row", { hasText: `${s} article` }).first()).toBeVisible();
  // Let the worker finish caching the app's files.
  await page.waitForTimeout(1500);

  await context.setOffline(true);
  await page.reload();
  await ready(page);
  const row = page.locator(".entry-row", { hasText: list[0].title ?? "" }).first();
  await expect(row).toBeVisible();

  // Open it while offline (opening marks it read): the change is queued,
  // then sent once back online.
  await page.keyboard.press("j");
  await page.waitForTimeout(500);
  await context.setOffline(false);
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect
    .poll(async () => (await entries(request, `feed_id=${feed.id}`)).filter((e) => e.read_at != null).length, { timeout: 15_000 })
    .toBeGreaterThan(0);
});
