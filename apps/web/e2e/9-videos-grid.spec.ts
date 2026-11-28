import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// The Videos grid after a list in three panes (lu-3na): the list's rows were
// measured, and the same rows became the grid's tiles. For a frame they
// filled the whole pane (its new width wasn't known yet), that height was
// kept as the rows' size, and the grid showed its first row of tiles, then
// about three rows of nothing. Also run in WebKit (the desktop app), where
// it showed. Runs after the earlier specs; works on its own.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  await page.request.post(path, { data: { email: EMAIL, password: PASSWORD } });
}

/** Subscribes (if needed) in a category and waits until the feed has been fetched. */
async function follow(page: Page, path: string, view: number) {
  const res = await page.request.post("/api/v1/subscriptions", {
    data: { url: `${BASE}${path}`, view_type: view },
  });
  expect([201, 409]).toContain(res.status());
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    const sub = lib.subscriptions.find((s: { url: string }) => s.url === `${BASE}${path}`);
    expect(sub?.last_success_at).toBeTruthy();
  }).toPass({ timeout: 20_000 });
}

type Prefs = { prefs: Record<string, unknown>; version: number };
const getPrefs = async (page: Page): Promise<Prefs> =>
  (await page.request.get("/api/v1/account/preferences")).json();
async function putPrefs(page: Page, prefs: Record<string, unknown>) {
  const { version } = await getPrefs(page);
  const res = await page.request.put("/api/v1/account/preferences", { data: { prefs, version } });
  expect(res.ok()).toBe(true);
}

const strip = (page: Page) => page.getByRole("navigation", { name: "Categories" });
const list = (page: Page) => page.getByRole("region", { name: "Entries" });

/** The grid's tiles fill rows one under the other, with no gap between them. */
async function expectNoGap(page: Page) {
  await expect(list(page).locator(".tile.video").first()).toBeVisible();
  await expect(async () => {
    const boxes = await list(page)
      .locator(".virtual-row")
      .evaluateAll((rows) =>
        rows
          .map((r) => {
            const b = r.getBoundingClientRect();
            const tile = r.querySelector(".tile")?.getBoundingClientRect();
            return {
              i: Number((r as HTMLElement).dataset.index),
              top: b.top,
              height: b.height,
              tile: tile?.height ?? 0,
            };
          })
          .sort((a, b) => a.i - b.i),
      );
    const lanes = boxes.filter((b) => Math.abs(b.top - (boxes[0]?.top ?? 0)) < 1).length;
    expect(lanes).toBeGreaterThan(1);
    const [first, second] = [boxes[0], boxes[lanes]];
    if (!first || !second) throw new Error("fewer than two rows of tiles");
    // A row is as tall as its tile (a few pixels of rounding), and the next
    // row starts where it ends.
    expect(Math.abs(first.height - first.tile)).toBeLessThan(first.tile * 0.1);
    expect(Math.abs(second.top - (first.top + first.height))).toBeLessThan(1);
  }).toPass({ timeout: 5_000 });
}

let saved: Prefs | undefined;

test.beforeEach(async ({ page }) => {
  await signIn(page);
  saved ??= await getPrefs(page);
  await follow(page, "/feed.xml", 0);
  await follow(page, "/channel.xml", 3);
});

test.afterAll(async ({ browser }) => {
  if (!saved) return;
  const page = await browser.newPage();
  await signIn(page);
  await putPrefs(page, saved.prefs);
  await page.close();
});

for (const scale of [1, 0.9]) {
  test(`Videos after Articles in three panes: no gap between rows (interface ${scale * 100}%)`, async ({
    page,
  }) => {
    await putPrefs(page, { ...saved?.prefs, uiScale: scale });
    await page.goto("/view/3");
    await expectNoGap(page);
    // Articles is a list beside the reader: a narrow pane of measured rows.
    await strip(page)
      .getByRole("link", { name: /^Articles/ })
      .click();
    await expect(list(page).locator(".entry-row").first()).toBeVisible();
    const narrow = (await list(page).boundingBox())?.width ?? 0;
    await strip(page)
      .getByRole("link", { name: /^Videos/ })
      .click();
    await expectNoGap(page);
    // (The pane did widen: three panes, then the grid beside the sidebar.)
    expect(narrow).toBeLessThan(((await list(page).boundingBox())?.width ?? 0) * 0.6);
    // And again from Everything, after the grid had been shown.
    await strip(page)
      .getByRole("link", { name: /^Everything/ })
      .click();
    await expect(list(page).locator(".entry-row").first()).toBeVisible();
    await strip(page)
      .getByRole("link", { name: /^Videos/ })
      .click();
    await expectNoGap(page);
  });
}
