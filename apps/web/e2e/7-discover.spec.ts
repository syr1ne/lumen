import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Discovery: preview a feed before following it, import only some feeds of
// an OPML file, and turn a page without a feed into one. Runs after the
// earlier specs; works on its own too.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

interface Sub {
  id: number;
  feed_id: number;
  url: string;
  title: string;
  folder_id?: number | null;
  hide_from_all?: boolean | null;
  view_type: number;
}

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  await page.request.post(path, { data: { email: EMAIL, password: PASSWORD } });
}

async function library(
  page: Page,
): Promise<{ subscriptions: Sub[]; folders: { id: number; name: string }[] }> {
  return (await page.request.get("/api/v1/library")).json();
}

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("preview a feed, then follow it with a name and settings", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Add a feed" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Add a feed" });
  await dialog.getByLabel(/Web page/).fill(`${BASE}/weekly.xml`);
  await dialog.getByRole("button", { name: "Find feeds" }).click();

  // The preview: title, site, entry count, posting rate, latest entries.
  await expect(dialog.getByRole("heading", { name: "E2E Weekly" })).toBeVisible();
  await expect(dialog.getByText(/Entries: 3 · about 1 a week/)).toBeVisible();
  await expect(dialog.getByText("One post a week.")).toBeVisible();
  const recent = dialog.getByRole("list", { name: "Latest entries" });
  await expect(recent.getByText("Week 3")).toBeVisible();
  await expect(recent.getByRole("listitem")).toHaveCount(3);

  await dialog.getByLabel("Title").fill("My weekly");
  await dialog.getByLabel("Show as").selectOption({ label: "Social" });
  await dialog.getByLabel(/Hide from the All timelines/).check();
  await dialog.getByRole("button", { name: "Subscribe" }).click();
  await expect(page).toHaveURL(/\/feed\/\d+$/);
  await expect(page.getByText("Following My weekly")).toBeVisible();

  const sub = (await library(page)).subscriptions.find((s) => s.url === `${BASE}/weekly.xml`);
  expect(sub?.title).toBe("My weekly");
  expect(sub?.view_type).toBe(1);
  expect(sub?.hide_from_all).toBe(true);

  // Previewing it again offers to open it instead.
  await page.getByRole("button", { name: "Add a feed" }).first().click();
  await dialog.getByLabel(/Web page/).fill(`${BASE}/weekly.xml`);
  await dialog.getByRole("button", { name: "Find feeds" }).click();
  await expect(dialog.getByText("You already follow this feed.")).toBeVisible();
  await dialog.getByRole("button", { name: "Open it" }).click();
  await expect(page).toHaveURL(new RegExp(`/feed/${sub?.feed_id}$`));
});

test("OPML import: preview, choose some feeds, import only those", async ({ page }) => {
  const res = await page.request.post("/api/v1/subscriptions", { data: { url: `${BASE}/feed.xml` } });
  expect([201, 409]).toContain(res.status());
  const opml = `<?xml version="1.0"?>
<opml version="2.0"><head><title>E2E export</title></head><body>
  <outline text="E2E Imports">
    <outline text="Import one" xmlUrl="${BASE}/imp1.xml"/>
    <outline text="Import two" xmlUrl="${BASE}/imp2.xml"/>
    <outline text="Import three" xmlUrl="${BASE}/imp3.xml"/>
  </outline>
  <outline text="Gazette" xmlUrl="${BASE}/feed.xml"/>
</body></opml>`;

  await page.goto("/settings/library");
  await page.getByLabel("Import OPML…").setInputFiles({
    name: "e2e.opml",
    mimeType: "text/x-opml",
    buffer: Buffer.from(opml),
  });
  await expect(page.getByText("Feeds: 4, new: 3")).toBeVisible();
  const tree = page.getByRole("list", { name: "Feeds in the file" });
  // The feed already followed can't be chosen.
  await expect(tree.getByText("Following")).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Import Gazette" })).toBeDisabled();
  // Every new feed starts chosen; leave one out.
  await expect(page.getByRole("checkbox", { name: "Choose every new feed in E2E Imports" })).toBeChecked();
  await page.getByRole("checkbox", { name: "Import Import three" }).uncheck();
  await page.getByRole("button", { name: "Import 2 feeds" }).click();
  await expect(page.getByText("Added 2, already followed 0, failed 0.")).toBeVisible();

  const lib = await library(page);
  const urls = lib.subscriptions.map((s) => s.url);
  expect(urls).toContain(`${BASE}/imp1.xml`);
  expect(urls).toContain(`${BASE}/imp2.xml`);
  expect(urls).not.toContain(`${BASE}/imp3.xml`);
  const folder = lib.folders.find((f) => f.name === "E2E Imports");
  expect(folder).toBeTruthy();
  expect(lib.subscriptions.find((s) => s.url === `${BASE}/imp1.xml`)?.folder_id).toBe(folder?.id);
});

test("page to feed: preview the items, follow the page, entries arrive", async ({ page }) => {
  await page.goto("/settings/library");
  await page.getByRole("button", { name: "Page to feed…" }).click();
  const dialog = page.getByRole("dialog", { name: "Discover" });
  await expect(dialog.getByRole("tab", { name: "Page to feed" })).toHaveAttribute("aria-selected", "true");
  await dialog.getByLabel("Page address").fill(`${BASE}/notices.html`);
  await dialog.getByLabel("Each item (required)").fill(".notice");
  await dialog.getByLabel("Title", { exact: true }).fill("h2");
  await dialog.getByLabel("Link", { exact: true }).fill("h2 a");
  await dialog.getByLabel("Date", { exact: true }).fill("time");
  await dialog.getByLabel("Date attribute").fill("datetime");
  await dialog.getByRole("button", { name: "Preview" }).click();
  await expect(dialog.getByText("Items found on “E2E Notices”: 2")).toBeVisible();
  await expect(dialog.getByText("Road works")).toBeVisible();

  await dialog.getByRole("button", { name: "Follow this page" }).click();
  await expect(page).toHaveURL(/\/feed\/\d+$/);
  const list = page.getByRole("region", { name: "Entries" });
  await expect(async () => {
    const button = page.getByRole("button", { name: /new entr/i });
    if (await button.isVisible()) await button.click();
    else await page.reload();
    await expect(list.getByText("Market day", { exact: true })).toBeVisible({ timeout: 2000 });
  }).toPass({ timeout: 20_000 });
  const sub = (await library(page)).subscriptions.find((s) => s.url.startsWith("scrape://"));
  expect(sub?.title).toBe("E2E Notices");
});
