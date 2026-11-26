import { expect, test, type Page } from "@playwright/test";
import { FIX, entries, ready, resetUi, seed, subscribe, treeRow } from "./helpers";

test.afterEach(async ({ request }) => resetUi(request));

async function setUi(page: Page, patch: Record<string, unknown>) {
  const ui = await (await page.request.get("/api/settings/ui")).json();
  const res = await page.request.put("/api/settings/ui", { data: { ...ui, ...patch } });
  expect(res.ok()).toBeTruthy();
}

test("theme button: every click changes the theme, from a dark device too", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/");
  await ready(page);
  await page.evaluate(() => localStorage.setItem("lumen.theme", "system"));
  await page.reload();
  await ready(page);
  const bg = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const button = page.locator(".corner button[aria-label*='theme']");
  let before = await bg();
  await expect(button).toHaveAttribute("aria-label", "Switch to light theme");
  for (let i = 0; i < 3; i++) {
    await button.click();
    await expect.poll(bg).not.toBe(before);
    before = await bg();
  }
  // Light device: system (light) → dark straight away.
  await page.emulateMedia({ colorScheme: "light" });
  await page.evaluate(() => localStorage.setItem("lumen.theme", "system"));
  await page.reload();
  await ready(page);
  await expect(button).toHaveAttribute("aria-label", "Switch to dark theme");
  before = await bg();
  await button.click();
  await expect.poll(bg).not.toBe(before);
});

test("layout side: right by default, left from Settings, no reload", async ({ page }) => {
  await page.goto("/");
  await ready(page);
  const x = (sel: string) => page.locator(sel).first().evaluate((el) => el.getBoundingClientRect().left);
  await expect(page.locator("html")).toHaveAttribute("data-side", "right");
  expect(await x(".sidebar")).toBeGreaterThan(await x(".timeline"));
  expect(await x(".timeline")).toBeGreaterThan(await x(".reader"));
  // Text still reads left to right.
  expect(await page.locator(".timeline").evaluate((el) => getComputedStyle(el).direction)).toBe("ltr");

  await page.keyboard.press("ControlOrMeta+,");
  await page.locator(".settings-tab", { hasText: "Appearance" }).click();
  await page.locator("label.setting", { hasText: "Layout side" }).locator("select").selectOption("left");
  await expect(page.locator("html")).toHaveAttribute("data-side", "left");
  await page.keyboard.press("Escape");
  expect(await x(".sidebar")).toBeLessThan(await x(".timeline"));
  await expect.poll(async () => (await (await page.request.get("/api/settings/ui")).json()).layout_side).toBe("left");
});

for (const side of ["right", "left"]) {
  test(`long articles scroll (${side} side, desktop and phone)`, async ({ page, request }) => {
    const s = seed();
    const feed = await subscribe(request, `/long.xml?seed=${s}`);
    const [entry] = await entries(request, `feed_id=${feed.id}`);
    await setUi(page, { layout_side: side, wide_mode: false });
    for (const viewport of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
      await page.setViewportSize(viewport);
      await page.goto(`/articles/feed/${feed.id}/entry/${entry.id}`);
      // Phones show one pane: open the entry from the list.
      if (viewport.width < 720) await page.locator(".entry-row", { hasText: `${s} long read` }).click();
      const scroller = page.locator(".reader-scroll");
      await expect(scroller).toBeVisible();
      await expect(page.locator(".prose")).toContainText(`${s} paragraph 3`);
      const box = (await scroller.boundingBox())!;
      // The reader fits the window and its content overflows inside it.
      expect(box.height).toBeLessThanOrEqual(viewport.height);
      expect(await scroller.evaluate((el) => el.scrollHeight > el.clientHeight + 500)).toBeTruthy();
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.wheel(0, 1200);
      await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBeGreaterThan(300);
      await scroller.evaluate((el) => el.scrollTo(0, el.scrollHeight));
      // The sanitiser drops ids, so find the last paragraph by its text.
      await expect(page.locator(".prose p", { hasText: `${s} the end` })).toBeInViewport();
    }
  });
}

test("expand / collapse all folders from one button", async ({ page, request }) => {
  const s = seed();
  const folder = await (await request.post("/api/folders", { data: { name: `${s} box` } })).json();
  await subscribe(request, `/articles.xml?seed=${s}&n=1`, { folderId: folder.id });
  await page.goto("/");
  await ready(page);
  const button = page.locator(".fold-all");
  const feed = treeRow(page, `${s} Articles`);
  // Make sure everything starts open.
  if ((await button.getAttribute("data-next")) === "expand") await button.click();
  await expect(button).toHaveAttribute("aria-label", "Collapse all folders");
  await expect(feed).toBeVisible();
  await button.click();
  await expect(button).toHaveAttribute("aria-label", "Expand all folders");
  await expect(feed).toHaveCount(0);
  await button.click();
  await expect(button).toHaveAttribute("aria-label", "Collapse all folders");
  await expect(feed).toBeVisible();
});

test("videos: Shorts hidden by default, the toggle shows them and is saved", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/videos.xml?seed=${s}`, { view: "videos" });
  await page.goto(`/videos/feed/${feed.id}`);
  const tiles = page.locator(".tile");
  await expect(tiles).toHaveCount(2);
  await expect(tiles.filter({ hasText: `${s} video short` })).toHaveCount(0);
  const toggle = page.locator(".shorts-toggle");
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await toggle.click();
  await expect(tiles).toHaveCount(3);
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await page.reload();
  await expect(tiles).toHaveCount(3);
  await page.locator(".shorts-toggle").click();
  await expect(tiles).toHaveCount(2);
});

test("popular sites: X maps to RSSHub and a refusal is explained", async ({ page, request }) => {
  // Point RSSHub at the fixture server, which has no X route (404).
  const before = await (await request.get("/api/settings/fetch")).json();
  await request.put("/api/settings/fetch", { data: { ...before, rsshub_url: FIX } });
  try {
    await page.goto("/");
    await ready(page);
    await page.getByRole("button", { name: "Add feed" }).first().click();
    await page.locator(".add-input input").fill("https://x.com/NASA");
    await page.keyboard.press("Enter");
    const error = page.locator(".modal .error");
    await expect(error).toContainText("X has no RSS feed of its own");
    await expect(error).toContainText("X credentials");
    await page.locator(".add-input input").fill("https://www.facebook.com/nasa");
    await page.keyboard.press("Enter");
    await expect(error).toContainText("Facebook can't be followed");
  } finally {
    await request.put("/api/settings/fetch", { data: before });
  }
});

test("saved answers belong to the signed-in account and stay small", async ({ page }) => {
  await page.goto("/");
  await ready(page);
  await page.waitForFunction(() => navigator.serviceWorker?.controller != null, undefined, { timeout: 15_000 }).catch(async () => {
    await page.reload();
    await page.waitForFunction(() => navigator.serviceWorker?.controller != null);
  });
  await page.reload();
  await ready(page);
  const me = await (await page.request.get("/api/account")).json();
  await expect
    .poll(() =>
      page.evaluate(async () => {
        const c = await caches.open("lumen-api-v1");
        const owner = await c.match("/__lumen/owner");
        const tree = await c.match("/api/tree", { ignoreVary: true });
        return [owner ? await owner.text() : null, tree?.headers.get("x-lumen-bytes") != null];
      }),
    )
    .toEqual([String(me.id), true]);
  // Another account's marker: nothing is read from the cache any more.
  await page.evaluate(async () => {
    const c = await caches.open("lumen-api-v1");
    await c.put("/__lumen/owner", new Response("999999"));
  });
  await page.reload();
  await ready(page);
  // The page dropped the foreign cache and claimed it again.
  await expect
    .poll(() => page.evaluate(async () => (await (await caches.open("lumen-api-v1")).match("/__lumen/owner"))?.text()))
    .toBe(String(me.id));
});
