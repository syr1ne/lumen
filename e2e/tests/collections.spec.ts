import { expect, test, type Page } from "@playwright/test";
import { entries, ready, seed, subscribe, treeRow } from "./helpers";

test("rules: build a rule in the editor and it applies to new entries", async ({ page, request }) => {
  const s = seed();
  await page.goto("/");
  await ready(page);
  await page.getByRole("button", { name: "Rules" }).click();
  await page.getByRole("button", { name: "New rule" }).click();
  await page.getByLabel("Rule name").fill(`${s} star first`);
  await page.getByRole("button", { name: "+ Add a condition" }).click();
  await page.locator(".cond input[aria-label=Value]").fill(`${s} article 1`);
  await page.locator("label.op", { hasText: "Mark as read" }).locator("input").uncheck();
  await page.locator("label.op", { hasText: /^Star$/ }).locator("input").check();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.locator(".toast", { hasText: "Rule saved" })).toBeVisible();
  await expect(page.locator(".rule-item", { hasText: `${s} star first` })).toBeVisible();
  await page.keyboard.press("Escape");

  const feed = await subscribe(request, `/articles.xml?seed=${s}&n=3`);
  const list = await entries(request, `feed_id=${feed.id}`);
  expect(list.find((e) => e.title === `${s} article 1`)?.starred_at).toBeTruthy();
  expect(list.find((e) => e.title === `${s} article 2`)?.starred_at).toBeFalsy();

  // Clean up so later tests aren't affected.
  const rules = await (await request.get("/api/rules")).json();
  for (const r of rules) await request.delete(`/api/rules/${r.id}`);
});

/** Lists, inboxes and smart folders live in Settings › Collections. */
async function openCollections(page: Page) {
  await page.keyboard.press("ControlOrMeta+,");
  await page.locator(".settings-tab", { hasText: "Collections" }).click();
}

test("the sidebar no longer lists collections", async ({ page }) => {
  await page.goto("/");
  await ready(page);
  await expect(page.locator(".sidebar .collection-head")).toHaveCount(0);
  await openCollections(page);
  for (const name of ["Lists", "Inboxes", "Smart folders"]) {
    await expect(page.locator(".collections-panel .section-head", { hasText: name })).toBeVisible();
  }
});

test("inboxes: create one, push an entry by webhook, delete it", async ({ page, request }) => {
  const s = seed();
  await page.goto("/");
  await ready(page);
  await openCollections(page);
  await page.getByRole("button", { name: "New inbox" }).click();
  await page.getByLabel("Handle").fill(s);
  await page.getByLabel("Title").fill(`${s} mail`);
  await page.getByRole("button", { name: "Create inbox" }).click();
  await expect(page.locator(".copy-row code").first()).toContainText(`/api/inboxes/${s}/webhook`);
  await page.keyboard.press("Escape");

  const inbox = (await (await request.get("/api/inboxes")).json()).find((i: any) => i.handle === s);
  const res = await request.post(`/api/inboxes/${s}/webhook`, {
    headers: { "X-Lumen-Secret": inbox.webhook_secret },
    data: { title: `${s} newsletter`, content: "<p>Hello from a webhook</p>" },
  });
  expect(res.ok()).toBeTruthy();
  expect((await request.post(`/api/inboxes/${s}/webhook`, { headers: { "X-Lumen-Secret": "nope" }, data: { title: "x" } })).status()).toBe(401);

  await openCollections(page);
  await page.locator(".collection-row", { hasText: `${s} mail` }).click();
  await expect(page.locator(".settings")).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(`/inbox/${inbox.id}$`));
  const row = page.locator(".entry-row", { hasText: `${s} newsletter` });
  await expect(row).toBeVisible();
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Delete entry" }).click();
  await expect(row).toHaveCount(0);
});

test("lists: add a feed from its menu, open the list, publish it", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}&n=2`);
  await page.goto("/");
  await ready(page);
  await treeRow(page, `${s} Articles`).click({ button: "right" });
  await page.getByRole("menuitem", { name: "New list with this feed…" }).click();
  await expect(page.getByRole("dialog", { name: "Edit list" })).toBeVisible();
  await page.locator("label.setting", { hasText: "Public page" }).locator("input").check();
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page).toHaveURL(/\/list\/\d+$/);
  await expect(page.locator(".entry-row")).toHaveCount(2);
  await openCollections(page);
  await expect(page.locator(".collection-row", { hasText: `${s} Articles` })).toBeVisible();
  await page.keyboard.press("Escape");

  const list = (await (await request.get("/api/lists")).json()).find((l: any) => l.title === `${s} Articles`);
  const html = await (await request.get(`/public/lists/${list.slug}`)).text();
  expect(html).toContain(`${s} article 1`);
});

test("smart folders: saved search with conditions", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}&n=4`);
  await page.goto("/");
  await ready(page);
  await openCollections(page);
  await page.getByRole("button", { name: "New smart folder" }).click();
  await page.getByLabel("Name").fill(`${s} evens`);
  await page.getByRole("button", { name: "+ Add a condition" }).click();
  await page.locator(".cond select[aria-label=Operator]").selectOption("regex");
  await page.locator(".cond input[aria-label=Value]").fill(`^${s} article [24]$`);
  await page.getByRole("button", { name: "Create smart folder" }).click();
  await expect(page).toHaveURL(/\/smart\/\d+$/);
  await expect(page.locator(".entry-row")).toHaveCount(2);
  await expect(page.locator(".pane-title")).toHaveText(`${s} evens`);
});
