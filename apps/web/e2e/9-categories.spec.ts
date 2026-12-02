import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Categories (ADR 0018): the tab strip, the sidebar's category groups, the
// add-feed window's category and folder, and Pictures / Videos filling the
// area beside the sidebar. Runs after the earlier specs; works on its own.
test.describe.configure({ mode: "serial" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

interface Sub {
  id: number;
  feed_id: number;
  url: string;
  folder_id?: number | null;
  view_type: number;
  last_success_at?: string | null;
}

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  await page.request.post(path, { data: { username: USERNAME, password: PASSWORD } });
}

async function library(
  page: Page,
): Promise<{ subscriptions: Sub[]; folders: { id: number; name: string }[] }> {
  return (await page.request.get("/api/v1/library")).json();
}

/** Subscribes (if needed) in a category and waits until the feed has been fetched. */
async function follow(page: Page, path: string, view: number): Promise<Sub> {
  const res = await page.request.post("/api/v1/subscriptions", {
    data: { url: `${BASE}${path}`, view_type: view },
  });
  expect([201, 409]).toContain(res.status());
  let found: Sub | undefined;
  await expect(async () => {
    found = (await library(page)).subscriptions.find((s) => s.url === `${BASE}${path}`);
    expect(found?.last_success_at).toBeTruthy();
  }).toPass({ timeout: 20_000 });
  return found as Sub;
}

async function folder(page: Page, name: string, category: number): Promise<number> {
  const existing = (await library(page)).folders.find((f) => f.name === name);
  if (existing) return existing.id;
  const res = await page.request.post("/api/v1/folders", { data: { name, category } });
  expect(res.status()).toBe(201);
  return (await res.json()).id;
}

const sidebar = (page: Page) => page.getByRole("navigation", { name: "Library" });
const strip = (page: Page) => page.getByRole("navigation", { name: "Categories" });
const group = (page: Page, name: string) =>
  sidebar(page)
    .locator(".category-group")
    .filter({ has: page.locator(".group-label", { hasText: name }) });

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("the Everything tab lists every category group; a category tab only its own", async ({ page }) => {
  await follow(page, "/feed.xml", 0);
  await follow(page, "/clips.xml", 3);
  await follow(page, "/gallery.xml", 2);
  await page.goto("/");
  await expect(strip(page).getByRole("link", { name: /^Everything/ })).toHaveAttribute(
    "aria-current",
    "page",
  );
  for (const name of ["Articles", "Social", "Pictures", "Videos", "Audio", "Notifications"]) {
    await expect(group(page, name)).toBeVisible();
  }
  await expect(group(page, "Videos").getByRole("link", { name: /E2E Clips/ })).toBeVisible();
  await expect(group(page, "Articles").getByRole("link", { name: /E2E Gazette/ })).toBeVisible();
  // The tab's whole list is the sidebar's All (ADR 0021), then Starred and the rest.
  await expect(sidebar(page).getByRole("link", { name: /^All/ })).toHaveAttribute("aria-current", "page");
  await expect(sidebar(page).getByRole("link", { name: "Starred" })).toBeVisible();

  await strip(page)
    .getByRole("link", { name: /^Videos/ })
    .click();
  await expect(page).toHaveURL(/\/view\/3$/);
  // The tab names the category: no group header repeats it, only its feeds.
  await expect(sidebar(page).locator(".category-head")).toHaveCount(0);
  await expect(group(page, "Articles")).toHaveCount(0);
  await expect(sidebar(page).getByRole("link", { name: /E2E Gazette/ })).toHaveCount(0);
  await expect(sidebar(page).getByRole("link", { name: /E2E Clips/ })).toBeVisible();
  // The folder tools stay on every tab.
  await expect(sidebar(page).getByRole("button", { name: "New folder" })).toBeVisible();
});

test("choosing a feed keeps the tab that holds it; a category's name opens and closes it", async ({
  page,
}) => {
  const clips = await follow(page, "/clips.xml", 3);
  await page.goto("/");
  await group(page, "Videos")
    .getByRole("link", { name: /E2E Clips/ })
    .click();
  await expect(page).toHaveURL(new RegExp(`/feed/${clips.feed_id}$`));
  // Everything holds every feed: it stays, and so does its sidebar.
  await expect(strip(page).getByRole("link", { name: /^Everything/ })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await expect(group(page, "Articles")).toBeVisible();

  // The category's name opens and closes its group; it doesn't switch tabs.
  const name = group(page, "Videos").getByRole("button", { name: /^Videos/ });
  await name.click();
  await expect(name).toHaveAttribute("aria-expanded", "false");
  await expect(group(page, "Videos").getByRole("link", { name: /E2E Clips/ })).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(`/feed/${clips.feed_id}$`));
  await name.click();
  await expect(name).toHaveAttribute("aria-expanded", "true");

  // On the Videos tab, its own feed keeps Videos.
  await strip(page)
    .getByRole("link", { name: /^Videos/ })
    .click();
  await sidebar(page)
    .getByRole("link", { name: /E2E Clips/ })
    .click();
  await expect(strip(page).getByRole("link", { name: /^Videos/ })).toHaveAttribute("aria-current", "page");
});

test("a category tab goes back to the feed it was left on; a reload stays; a moved feed falls back to All", async ({
  page,
}) => {
  const gazette = await follow(page, "/feed.xml", 0);
  const clips = await follow(page, "/clips.xml", 3);
  const tab = (name: RegExp) => strip(page).getByRole("link", { name });
  const path = (want: string) => (url: URL) => url.pathname === want;
  try {
    await page.goto("/view/0");
    await sidebar(page)
      .getByRole("link", { name: /E2E Gazette/ })
      .click();
    await expect(page).toHaveURL(path(`/feed/${gazette.feed_id}`));
    // Away and back: the feed again, in its tab.
    await tab(/^Videos/).click();
    await expect(page).toHaveURL(path("/view/3"));
    await tab(/^Articles/).click();
    await expect(page).toHaveURL(path(`/feed/${gazette.feed_id}`));
    await expect(tab(/^Articles/)).toHaveAttribute("aria-current", "page");
    // A reload stays there, in the same tab (not Everything).
    await page.reload();
    await expect(page).toHaveURL(path(`/feed/${gazette.feed_id}`));
    await expect(tab(/^Articles/)).toHaveAttribute("aria-current", "page");
    // The open tab again: its All (and it forgets the feed).
    await tab(/^Articles/).click();
    await expect(page).toHaveURL(path("/view/0"));
    await tab(/^Videos/).click();
    await expect(tab(/^Articles/)).toHaveAttribute("href", "/view/0");
    // Everything always opens on All.
    await tab(/^Everything/).click();
    await expect(page).toHaveURL(path("/"));

    // Left on a feed that then moves to another category: All.
    await tab(/^Videos/).click();
    await sidebar(page)
      .getByRole("link", { name: /E2E Clips/ })
      .click();
    await expect(page).toHaveURL(path(`/feed/${clips.feed_id}`));
    await tab(/^Articles/).click();
    await expect(tab(/^Videos/)).toHaveAttribute("href", `/feed/${clips.feed_id}`);
    await page.request.patch(`/api/v1/subscriptions/${clips.id}`, { data: { view_type: 0 } });
    // The library follows (live), and the tab with it.
    await expect(tab(/^Videos/)).toHaveAttribute("href", "/view/3", { timeout: 10_000 });
  } finally {
    await page.request.patch(`/api/v1/subscriptions/${clips.id}`, { data: { view_type: 3 } });
  }
});

test("a category tab chosen on Everything opens that tab and its sidebar, even on the feed it was left on", async ({
  page,
}) => {
  const gazette = await follow(page, "/feed.xml", 0);
  const clips = await follow(page, "/clips.xml", 3);
  const tab = (name: RegExp) => strip(page).getByRole("link", { name });
  const path = (want: string) => (url: URL) => url.pathname === want;
  /** The one tab shown as open, to the eye and to screen readers. */
  const open = async (name: RegExp) => {
    await expect(tab(name)).toHaveAttribute("aria-current", "page");
    await expect(tab(name)).toHaveClass(/\bactive\b/);
    await expect(strip(page).locator("[aria-current]")).toHaveCount(1);
    await expect(strip(page).locator(".cell.active")).toHaveCount(1);
  };
  const ownSidebar = async (feed: RegExp) => {
    // The category's own sidebar: no category groups, its feed chosen.
    await expect(sidebar(page).locator(".category-head")).toHaveCount(0);
    await expect(sidebar(page).getByRole("link", { name: feed })).toHaveClass(/\bactive\b/);
  };

  // Each tab left on its feed.
  await page.goto("/");
  for (const [name, feed, id] of [
    [/^Articles/, /E2E Gazette/, gazette.feed_id],
    [/^Videos/, /E2E Clips/, clips.feed_id],
  ] as const) {
    await tab(name).click();
    await sidebar(page).getByRole("link", { name: feed }).click();
    await expect(page).toHaveURL(path(`/feed/${id}`));
    await open(name);
  }

  // From Everything, each tab opens on its feed, as that tab.
  for (const [name, feed, id] of [
    [/^Articles/, /E2E Gazette/, gazette.feed_id],
    [/^Videos/, /E2E Clips/, clips.feed_id],
  ] as const) {
    await tab(/^Everything/).click();
    await expect(page).toHaveURL(path("/"));
    await tab(name).click();
    await expect(page).toHaveURL(path(`/feed/${id}`));
    await open(name);
    await ownSidebar(feed);
  }

  // A feed chosen in Everything's sidebar stays on Everything…
  await tab(/^Everything/).click();
  await group(page, "Articles")
    .getByRole("link", { name: /E2E Gazette/ })
    .click();
  await expect(page).toHaveURL(path(`/feed/${gazette.feed_id}`));
  await open(/^Everything/);
  await expect(group(page, "Videos")).toBeVisible();
  // …and its tab, left on that very feed, switches only the tab; Back leaves the feed.
  await tab(/^Articles/).click();
  await open(/^Articles/);
  await expect(page).toHaveURL(path(`/feed/${gazette.feed_id}`));
  await ownSidebar(/E2E Gazette/);
  await page.goBack();
  await expect(page).toHaveURL(path("/"));
  await open(/^Everything/);
  await expect(group(page, "Videos")).toBeVisible();
  // A middle click still opens the tab elsewhere: the cell is a real link.
  await expect(tab(/^Articles/)).toHaveAttribute("href", `/feed/${gazette.feed_id}`);
  // Its key does as its cell does.
  await page.keyboard.press("2");
  await expect(page).toHaveURL(path(`/feed/${gazette.feed_id}`));
  await open(/^Articles/);
  await ownSidebar(/E2E Gazette/);
});

test("Starred, Read later and History follow the tab (ADR 0021)", async ({ page }) => {
  const gazette = await follow(page, "/feed.xml", 0);
  const clips = await follow(page, "/clips.xml", 3);
  const first = async (feedId: number): Promise<number> =>
    (await (await page.request.get(`/api/v1/entries?feed_id=${feedId}&limit=1`)).json()).entries[0].id;
  const article = await first(gazette.feed_id);
  const video = await first(clips.feed_id);
  await page.request.post("/api/v1/entries/state", { data: { ids: [article, video], starred: true } });
  const entries = page.getByRole("region", { name: "Entries" });
  const row = (id: number) => entries.locator(`[data-entry-id="${id}"]`);
  const path = (want: string) => (url: URL) => url.pathname === want;

  // A category tab: its whole list is the sidebar's All.
  await page.goto("/view/0");
  await expect(sidebar(page).getByRole("link", { name: /^All/ })).toHaveAttribute("aria-current", "page");
  // Starred there: the starred articles only.
  await sidebar(page).getByRole("link", { name: "Starred" }).click();
  await expect(page).toHaveURL(path("/view/0/starred"));
  await expect(sidebar(page).getByRole("link", { name: "Starred" })).toHaveAttribute("aria-current", "page");
  await expect(sidebar(page).getByRole("link", { name: /^All/ })).not.toHaveAttribute("aria-current", "page");
  await expect(strip(page).getByRole("link", { name: /^Articles/ })).toHaveAttribute("aria-current", "page");
  await expect(row(article)).toBeVisible();
  await expect(row(video)).toHaveCount(0);

  // Another tab keeps the collection: starred videos.
  await strip(page)
    .getByRole("link", { name: /^Videos/ })
    .click();
  await expect(page).toHaveURL(path("/view/3/starred"));
  await expect(row(video)).toBeVisible();
  await expect(row(article)).toHaveCount(0);

  // Everything: every starred entry.
  await strip(page)
    .getByRole("link", { name: /^Everything/ })
    .click();
  await expect(page).toHaveURL(path("/starred"));
  await expect(row(article)).toBeVisible();
  await expect(row(video)).toBeVisible();

  // The other collections follow the tab the same way; All leaves them.
  await strip(page)
    .getByRole("link", { name: /^Articles/ })
    .click();
  await sidebar(page).getByRole("link", { name: "History" }).click();
  await expect(page).toHaveURL(path("/view/0/history"));
  await sidebar(page).getByRole("link", { name: /^All/ }).click();
  await expect(page).toHaveURL(path("/view/0"));
  await page.request.post("/api/v1/entries/state", { data: { ids: [article, video], starred: false } });
});

test("new folder: in the tab's category, or the one chosen on Everything", async ({ page }) => {
  await page.goto("/view/3");
  await sidebar(page).getByRole("button", { name: "New folder" }).click();
  const dialog = page.getByRole("dialog", { name: "New folder" });
  await expect(dialog.getByText("In Videos")).toBeVisible();
  await expect(dialog.getByLabel("Category")).toHaveCount(0);
  await dialog.getByRole("button", { name: "Close" }).click();

  await page.goto("/");
  await sidebar(page).getByRole("button", { name: "New folder" }).click();
  await dialog.getByLabel("Name").fill("Audio shelf");
  await dialog.getByLabel("Category").selectOption({ label: "Audio" });
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(group(page, "Audio").getByRole("link", { name: /Audio shelf/ })).toBeVisible();
  const made = (await library(page)).folders.find((f) => f.name === "Audio shelf") as {
    id: number;
    category?: number;
  };
  expect(made.category).toBe(4);
  await page.request.delete(`/api/v1/folders/${made.id}`);
});

test("add a feed: Category above Folder, folders follow the category, All with no folder", async ({
  page,
}) => {
  const clipsFolder = await folder(page, "Clip shelf", 3);
  await folder(page, "Reading", 0);
  const open = async () => {
    await page.goto("/");
    await page.getByRole("button", { name: "Add a feed" }).first().click();
    const dialog = page.getByRole("dialog", { name: "Add a feed" });
    await dialog.getByLabel(/Web page/).fill(`${BASE}/fresh.xml`);
    await dialog.getByRole("button", { name: "Find feeds" }).click();
    await expect(dialog.getByRole("heading", { name: "E2E Fresh" })).toBeVisible();
    return dialog;
  };
  const dialog = await open();
  const category = dialog.getByLabel("Category");
  const folderSelect = dialog.getByLabel("Folder");
  // Category comes first, above the folder.
  const [c, f] = [await category.boundingBox(), await folderSelect.boundingBox()];
  expect(c && f && c.y < f.y).toBe(true);
  // On the Everything tab: the feed's suggestion, and that category's folders only.
  await expect(category).toHaveValue("0");
  await expect(folderSelect.locator("option", { hasText: "Reading" })).toHaveCount(1);
  await expect(folderSelect.locator("option", { hasText: "Clip shelf" })).toHaveCount(0);
  await category.selectOption({ label: "Videos" });
  await expect(folderSelect.locator("option", { hasText: "Clip shelf" })).toHaveCount(1);
  await expect(folderSelect.locator("option", { hasText: "Reading" })).toHaveCount(0);
  // All: every folder, by category; a folder decides the category.
  await category.selectOption({ label: "All categories" });
  await expect(folderSelect.locator("option", { hasText: "Clip shelf" })).toHaveCount(1);
  await expect(folderSelect.locator("option", { hasText: "Reading" })).toHaveCount(1);
  await folderSelect.selectOption({ label: "Clip shelf" });
  // The old "hide from All" option is gone; Hide replaces it.
  await expect(dialog.getByText(/Hide from the All timelines/)).toHaveCount(0);
  await expect(dialog.getByLabel(/^Hide/)).not.toBeChecked();
  await dialog.getByRole("button", { name: "Subscribe" }).click();
  await expect(page).toHaveURL(/\/feed\/\d+$/);
  let sub = (await library(page)).subscriptions.find((s) => s.url === `${BASE}/fresh.xml`);
  expect(sub?.view_type).toBe(3);
  expect(sub?.folder_id).toBe(clipsFolder);
  await page.request.delete(`/api/v1/subscriptions/${sub?.id}`);

  // All with no folder: the feed's suggested category (Articles).
  const again = await open();
  await again.getByLabel("Category").selectOption({ label: "All categories" });
  await expect(again.getByText(/the feed goes to Articles/)).toBeVisible();
  await again.getByRole("button", { name: "Subscribe" }).click();
  await expect(page).toHaveURL(/\/feed\/\d+$/);
  sub = (await library(page)).subscriptions.find((s) => s.url === `${BASE}/fresh.xml`);
  expect(sub?.view_type).toBe(0);
  expect(sub?.folder_id ?? null).toBeNull();
  await page.request.delete(`/api/v1/subscriptions/${sub?.id}`);
});

test("pictures fill the area beside the sidebar; a tile opens the lightbox, the full entry opens over the grid", async ({
  page,
}) => {
  await follow(page, "/gallery.xml", 2);
  await page.goto("/view/2");
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByRole("button", { name: "Mountain" })).toBeVisible();
  // No reader column: the grid is wide.
  await expect(page.getByRole("region", { name: "Reader" })).toBeHidden();
  expect((await list.boundingBox())?.width ?? 0).toBeGreaterThan(900);

  await list.getByRole("button", { name: "Mountain" }).click();
  const box = page.getByRole("dialog", { name: "Media viewer" });
  await expect(box).toBeVisible();
  await expect(box.getByText("E2E Gallery")).toBeVisible();
  await expect(box.getByRole("button", { name: "Star" })).toBeVisible();
  await expect(box.getByRole("button", { name: "Read later" })).toBeVisible();
  await box.getByRole("button", { name: "Open the full entry" }).click();
  await expect(box).toBeHidden();
  const look = page.getByRole("dialog", { name: "Quick look" });
  await expect(look.getByText("A mountain at dawn.")).toBeVisible();
  await expect(look.getByRole("button", { name: "Open in the reader" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(look).toBeHidden();
  await expect(list.getByRole("button", { name: "Mountain" })).toBeVisible();
  await expect(page).toHaveURL(/\/view\/2$/);
});

test("social is one centred column of posts beside the sidebar, opened over the list", async ({ page }) => {
  await follow(page, "/social.xml", 1);
  await page.goto("/view/1");
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("Posting from the e2e social feed.")).toBeVisible();
  // No reader column: the list is wide, the posts a centred column.
  await expect(page.getByRole("region", { name: "Reader" })).toBeHidden();
  const listBox = (await list.boundingBox()) ?? { x: 0, width: 0 };
  expect(listBox.width).toBeGreaterThan(900);
  const post = list.locator(".social-card").filter({ hasText: "Posting from the e2e social feed." });
  const postBox = (await post.boundingBox()) ?? { x: 0, width: 0 };
  expect(postBox.width).toBeLessThan(700);
  expect(Math.abs(postBox.x - listBox.x - (listBox.width - postBox.width) / 2)).toBeLessThan(20);
  // The author is named once; the actions show on hover.
  await expect(post.getByText("Ana", { exact: true })).toBeVisible();
  await post.hover();
  await expect(post.getByRole("link", { name: "Open the original" })).toBeVisible();
  await post.getByRole("button", { name: "Ana" }).click();
  const look = page.getByRole("dialog", { name: "Quick look" });
  // The post has no title: its first words are the headline (5225640,
  // lu-hpw.10), here all of them, and the post follows in full.
  await expect(
    look.getByRole("heading", { level: 1, name: "Posting from the e2e social feed." }),
  ).toBeVisible();
  await expect(look.locator(".article-body").getByText("Posting from the e2e social feed.")).toBeVisible();
  await expect(look.getByRole("button", { name: "Open in the reader" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(look).toBeHidden();
  await expect(page).toHaveURL(/\/view\/1$/);
});

test("at every interface size the viewer covers the window and menus open at the pointer", async ({
  page,
}) => {
  await follow(page, "/gallery.xml", 2);
  const viewport = page.viewportSize() ?? { width: 0, height: 0 };
  for (const uiScale of [0.8, 1.1]) {
    await page.request.put("/api/v1/account/preferences", { data: { prefs: { uiScale } } });
    await page.goto("/view/2");
    const list = page.getByRole("region", { name: "Entries" });
    const tile = list.getByRole("button", { name: "Mountain" });
    await expect(tile).toBeVisible();
    await expect
      .poll(() => page.evaluate(() => document.documentElement.style.getPropertyValue("--ui-scale")))
      .toBe(String(uiScale));

    const at = (await tile.boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
    await page.mouse.click(at.x + at.width / 2, at.y + at.height / 2, { button: "right" });
    const menu = page.getByRole("menu");
    await expect(menu).toBeVisible();
    const m = (await menu.boundingBox()) ?? { x: 0, y: 0 };
    expect(Math.abs(m.x - (at.x + at.width / 2))).toBeLessThan(12);
    expect(Math.abs(m.y - (at.y + at.height / 2))).toBeLessThan(12);
    await page.keyboard.press("Escape");

    await tile.click();
    const box = page.getByRole("dialog", { name: "Media viewer" });
    await expect(box).toBeVisible();
    const b = (await box.boundingBox()) ?? { x: -1, y: -1, width: 0, height: 0 };
    expect(Math.round(b.x)).toBe(0);
    expect(Math.round(b.y)).toBe(0);
    expect(Math.abs(b.width - viewport.width)).toBeLessThan(2);
    expect(Math.abs(b.height - viewport.height)).toBeLessThan(2);
    await page.keyboard.press("Escape");
    await expect(box).toBeHidden();
  }
  await page.request.put("/api/v1/account/preferences", { data: { prefs: {} } });
});
