import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Timeline: sort order, mark above with undo, history. Runs after
// 1-reader.spec.ts (which creates the account); works on its own too.
test.describe.configure({ mode: "serial" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";
const URL = `http://127.0.0.1:${FEED_PORT}/many.xml`;
const mod = process.platform === "darwin" ? "Meta" : "Control";

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  if (meta.setup_required) {
    await page.request.post("/api/v1/auth/signup", { data: { username: USERNAME, password: PASSWORD } });
  } else {
    await page.request.post("/api/v1/auth/login", { data: { username: USERNAME, password: PASSWORD } });
  }
}

/** Follows the five-story feed (once) and returns its feed id. */
async function follow(page: Page): Promise<number> {
  const res = await page.request.post("/api/v1/subscriptions", { data: { url: URL } });
  expect([201, 409]).toContain(res.status());
  let feedId = 0;
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    const sub = lib.subscriptions.find((s: { url: string }) => s.url === URL);
    expect(sub?.last_success_at).toBeTruthy();
    feedId = sub.feed_id;
  }).toPass({ timeout: 20_000 });
  return feedId;
}

type Summary = { id: number; title: string };

async function titles(page: Page, query: string): Promise<string[]> {
  const page1 = await (await page.request.get(`/api/v1/entries?${query}`)).json();
  return page1.entries.map((e: Summary) => e.title);
}

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("oldest first, and back to newest first", async ({ page }) => {
  const feedId = await follow(page);
  await page.goto(`/feed/${feedId}`);
  const list = page.getByRole("region", { name: "Entries" });
  const rows = list.locator(".entry-title");
  await expect(rows.first()).toHaveText("Many 1");
  const sort = list.getByRole("button", { name: "Oldest first" });
  await sort.click();
  await expect(sort).toHaveAttribute("aria-pressed", "true");
  await expect(rows.first()).toHaveText("Many 5");
  await expect(rows).toHaveText(["Many 5", "Many 4", "Many 3", "Many 2", "Many 1"]);
  await sort.click();
  await expect(rows.first()).toHaveText("Many 1");
});

test("mark above as read, then undo restores exactly those", async ({ page }) => {
  const feedId = await follow(page);
  // Start unread, except Many 1: it must stay read through the undo.
  const all: Summary[] = (await (await page.request.get(`/api/v1/entries?feed_id=${feedId}`)).json()).entries;
  const id = (title: string) => all.find((e) => e.title === title)?.id ?? 0;
  await page.request.post("/api/v1/entries/state", { data: { ids: all.map((e) => e.id), read: false } });
  await page.request.post("/api/v1/entries/state", { data: { ids: [id("Many 1")], read: true } });

  await page.goto(`/feed/${feedId}`);
  const list = page.getByRole("region", { name: "Entries" });
  // Opening Many 3 marks it read too.
  await list.getByText("Many 3", { exact: true }).click();
  await expect(
    page.getByRole("region", { name: "Reader" }).getByRole("heading", { name: "Many 3" }),
  ).toBeVisible();
  await expect
    .poll(() => titles(page, `feed_id=${feedId}&unread=true`))
    .toEqual(["Many 2", "Many 4", "Many 5"]);

  await page.keyboard.press(`${mod}+k`);
  await page
    .getByRole("dialog", { name: "Command palette" })
    .getByRole("combobox")
    .fill("Mark above as read");
  await page.keyboard.press("Enter");
  const undo = page.getByRole("button", { name: /Marked 1 as read/ });
  await expect(undo).toBeVisible();
  await expect.poll(() => titles(page, `feed_id=${feedId}&unread=true`)).toEqual(["Many 4", "Many 5"]);

  await undo.click();
  await expect
    .poll(() => titles(page, `feed_id=${feedId}&unread=true`))
    .toEqual(["Many 2", "Many 4", "Many 5"]);
  // ⌘Z has nothing left to undo.
  await list.click({ position: { x: 5, y: 5 } });
  await page.keyboard.press(`${mod}+z`);
  await expect(page.getByText("Nothing to undo")).toBeVisible();
});

test("history lists what was read, most recent first", async ({ page }) => {
  const feedId = await follow(page);
  await page.goto("/");
  await page.getByRole("link", { name: "History" }).click();
  await expect(page).toHaveURL(/\/history$/);
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByRole("heading", { name: "History" })).toBeVisible();
  await expect(list.getByText("Many 3", { exact: true })).toBeVisible();
  await expect(list.getByText("Many 4", { exact: true })).toBeHidden();
  // The API agrees: read entries only.
  const read = await titles(page, `history=true&feed_id=${feedId}`);
  expect(read).toContain("Many 3");
  expect(read).not.toContain("Many 4");
});

/** Rows of the timeline that overlap the next one (single-column lists). */
async function overlappingRows(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const rows = [...document.querySelectorAll<HTMLElement>(".timeline .virtual-row")]
      .map((el) => ({ i: Number(el.dataset.index), r: el.getBoundingClientRect() }))
      .sort((a, b) => a.i - b.i);
    const bad: string[] = [];
    for (let k = 0; k + 1 < rows.length; k++) {
      const a = rows[k];
      const n = rows[k + 1];
      if (a && n && Math.abs(a.r.left - n.r.left) < 2 && a.r.bottom > n.r.top + 1)
        bad.push(`${a.i}->${n.i} by ${Math.round(a.r.bottom - n.r.top)}px`);
    }
    return bad;
  });
}

test("rows never overlap when new entries arrive and entries are opened", async ({ page }) => {
  await follow(page);
  await page.goto("/");
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.locator(".entry-row").first()).toBeVisible();
  // New entries of very different heights arrive while reading; the library
  // reloads, and opening entries refetches the list.
  const arrivals = `http://127.0.0.1:${FEED_PORT}/arrivals.xml`;
  const res = await page.request.post("/api/v1/subscriptions", { data: { url: arrivals } });
  expect([201, 409]).toContain(res.status());
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    expect(lib.subscriptions.find((s: { url: string }) => s.url === arrivals)?.last_success_at).toBeTruthy();
  }).toPass({ timeout: 20_000 });
  await page.waitForTimeout(1000);
  for (let k = 0; k < 4; k++) {
    await list.locator(".entry-row").nth(k).click();
    await page.waitForTimeout(400);
    expect(await overlappingRows(page)).toEqual([]);
  }
});
