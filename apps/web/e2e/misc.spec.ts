import { expect, type Page, test } from "@playwright/test";

// The app shell (batch B13): old bookmarks, the crash screen, the welcome
// hints, Settings › About, and a few list details. Runs after the reader
// specs (it needs the E2E Gazette feed) and leaves one account behind.
test.describe.configure({ mode: "serial" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";

async function signIn(page: Page, username = USERNAME) {
  const res = await page.request.post("/api/v1/auth/login", { data: { username, password: PASSWORD } });
  expect(res.ok()).toBe(true);
}

/** The Gazette's feed id and its entries' ids, newest first. */
async function gazette(page: Page): Promise<{ feed: number; entries: { id: number; title: string }[] }> {
  const library = await (await page.request.get("/api/v1/library")).json();
  const sub = library.subscriptions.find((s: { title: string }) => s.title.includes("E2E Gazette"));
  expect(sub).toBeTruthy();
  const page1 = await (await page.request.get(`/api/v1/entries?feed_id=${sub.feed_id}`)).json();
  return { feed: sub.feed_id, entries: page1.entries };
}

test("old bookmarks land on today's routes", async ({ page }) => {
  await signIn(page);
  const { feed, entries } = await gazette(page);
  const first = entries.find((e) => e.title === "First story");
  expect(first).toBeTruthy();

  await page.goto(`/articles/feed/${feed}/entry/${first?.id}`);
  await expect(page).toHaveURL(new RegExp(`/feed/${feed}\\?entry=${first?.id}$`));
  await expect(
    page.getByRole("region", { name: "Reader" }).getByRole("heading", { name: "First story" }),
  ).toBeVisible();

  await page.goto("/pictures");
  await expect(page).toHaveURL(/\/view\/2$/);

  await page.goto("/search/story");
  await expect(page).toHaveURL(/\/\?q=story$/);
  await expect(page.getByRole("searchbox", { name: "Search this list" })).toHaveValue("story");

  await page.goto("/inbox/3");
  await expect(page).toHaveURL(/\/$/);
});

test("a crash shows a way out", async ({ page }) => {
  await signIn(page);
  await page.addInitScript(() => localStorage.setItem("lumen.dev", "1"));
  await page.goto("/?crash");
  const crash = page.getByRole("alert");
  await expect(crash.getByRole("heading", { name: "Something went wrong" })).toBeVisible();
  await expect(crash.getByRole("button", { name: "Reload" })).toBeVisible();
  await expect(crash.getByRole("link", { name: "Open in safe mode" })).toHaveAttribute("href", "/?safe");
  await crash.getByText("Details", { exact: true }).click();
  await expect(crash.locator("pre")).toContainText("Crash test (?crash)");
  // Without the test flag, ?crash does nothing.
  const plain = await page.context().browser()?.newContext();
  if (plain) {
    const p = await plain.newPage();
    await signIn(p);
    await p.goto("/?crash");
    await expect(p.getByRole("navigation", { name: "Library" })).toBeVisible();
    await plain.close();
  }
});

test("a new account gets the welcome hints until it dismisses them", async ({ page, browser }) => {
  await signIn(page);
  const username = "welcome";
  const existing = await (await page.request.get(`/api/v1/admin/users?q=${username}`)).json();
  for (const u of existing.users ?? []) await page.request.delete(`/api/v1/admin/users/${u.id}`);
  const invite = await (await page.request.post("/api/v1/admin/invites", { data: { note: "e2e" } })).json();

  const context = await browser.newContext();
  const other = await context.newPage();
  try {
    const res = await other.request.post("/api/v1/auth/signup", {
      data: { username, password: PASSWORD, invite_code: invite.code },
      headers: { "sec-fetch-site": "same-origin" },
    });
    expect(res.ok()).toBe(true);
    await other.goto("/");
    const hints = other.getByRole("region", { name: "Welcome to Lumen" });
    await expect(hints).toBeVisible();
    await expect(hints.getByRole("button", { name: /Add a feed/ })).toBeVisible();
    await expect(hints.getByRole("button", { name: /Discover/ })).toBeVisible();
    await hints.getByRole("button", { name: "Hide these tips" }).click();
    await expect(hints).toBeHidden();
    await expect(other.getByText(/No feeds yet/)).toBeVisible();
    // Dismissed for good: synced to the account, so a reload keeps it.
    await expect
      .poll(async () => (await (await other.request.get("/api/v1/account/preferences")).json()).prefs)
      .toMatchObject({ welcomeDone: true });
    await other.reload();
    await expect(other.getByText(/No feeds yet/)).toBeVisible();
    await expect(other.getByRole("region", { name: "Welcome to Lumen" })).toBeHidden();
  } finally {
    await context.close();
    const users = await (await page.request.get(`/api/v1/admin/users?q=${username}`)).json();
    for (const u of users.users ?? []) await page.request.delete(`/api/v1/admin/users/${u.id}`);
  }
});

test("Settings › About: versions, diagnostics and the welcome tips again", async ({ page }) => {
  await signIn(page);
  await page.goto("/settings/about");
  await expect(page.locator(".about-versions")).toContainText("Server");
  await expect(page.getByRole("button", { name: "Copy diagnostics" })).toBeVisible();
  await page.getByRole("button", { name: "Show the welcome tips again" }).click();
  await expect(page).toHaveURL(/\/$/);
  const dialog = page.getByRole("dialog", { name: "Welcome to Lumen" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Hide these tips" }).click();
  await expect(dialog).toBeHidden();
});

test("entry menu goes to the feed", async ({ page }) => {
  await signIn(page);
  await page.goto("/");
  const list = page.getByRole("region", { name: "Entries" });
  const menu = page.getByRole("menu");
  // Rows can settle (re-measure) just after the list loads, which closes an
  // open menu: open it until it stays.
  await expect(async () => {
    await list.getByText("Second story", { exact: true }).click({ button: "right" });
    await expect(menu.getByRole("menuitem", { name: "Quick look" })).toBeVisible({ timeout: 1000 });
  }).toPass({ timeout: 10_000 });
  await menu.getByRole("menuitem", { name: /Go to E2E Gazette/ }).click();
  await expect(page).toHaveURL(/\/feed\/\d+\?entry=\d+$/);
});

test("rename a feed in place, and resize the sidebar", async ({ page }) => {
  await signIn(page);
  await page.goto("/");
  const library = page.getByRole("navigation", { name: "Library" });
  await library.getByRole("link", { name: /E2E Gazette/ }).dblclick();
  const field = library.getByRole("textbox", { name: "Rename" });
  await field.fill("Gazette renamed");
  await field.press("Enter");
  await expect(library.getByRole("link", { name: /Gazette renamed/ })).toBeVisible();
  // Empty restores the feed's own title.
  await library.getByRole("link", { name: /Gazette renamed/ }).dblclick();
  await library.getByRole("textbox", { name: "Rename" }).fill("");
  await library.getByRole("textbox", { name: "Rename" }).press("Enter");
  await expect(library.getByRole("link", { name: /E2E Gazette/ })).toBeVisible();

  const rule = page.getByRole("separator", { name: "Sidebar width" });
  const before = (await library.boundingBox())?.width ?? 0;
  await rule.focus();
  // The sidebar is on the right by default: ← widens it.
  await page.keyboard.press("Shift+ArrowLeft");
  await expect.poll(async () => (await library.boundingBox())?.width ?? 0).toBeGreaterThan(before + 30);
  await rule.dblclick();
  await expect
    .poll(async () => Math.round((await library.boundingBox())?.width ?? 0))
    .toBe(Math.round(before));
});

test("re-fetch ignoring the cache says how it went", async ({ page }) => {
  await signIn(page);
  await page.goto("/");
  const library = page.getByRole("navigation", { name: "Library" });
  const toasts = page.locator(".toasts");
  // At most once every 10 s per feed: try again if the feed was just fetched.
  await expect(async () => {
    await library.getByRole("link", { name: /E2E Gazette/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Re-fetch (ignore cache)" }).click();
    await expect(toasts.getByText(/The feed is up to date|new entr/)).toBeVisible({ timeout: 8000 });
  }).toPass({ timeout: 40_000, intervals: [3000] });
});

test("a folder's own entry order wins over the account's", async ({ page }) => {
  await signIn(page);
  const { feed } = await gazette(page);
  const folder = (await (await page.request.post("/api/v1/folders", { data: { name: "B13 order" } })).json())
    .id;
  const lib = await (await page.request.get("/api/v1/library")).json();
  const sub = lib.subscriptions.find((s: { feed_id: number }) => s.feed_id === feed);
  try {
    await page.request.patch(`/api/v1/subscriptions/${sub.id}`, { data: { folder_id: folder } });
    await page.request.patch(`/api/v1/folders/${folder}`, { data: { entry_order: "oldest" } });
    await page.goto(`/folder/${folder}`);
    const list = page.getByRole("region", { name: "Entries" });
    const rows = list.locator("[data-entry-id] .entry-title");
    await expect(rows.first()).toHaveText("First story");
    // The list's sort button says the folder decides.
    await page.getByRole("button", { name: "Oldest first" }).click();
    await expect(page.locator(".toasts").getByText(/The folder “B13 order” sets this/)).toBeVisible();
    await expect(rows.first()).toHaveText("First story");
  } finally {
    await page.request.patch(`/api/v1/subscriptions/${sub.id}`, {
      data: { folder_id: sub.folder_id ?? null },
    });
    await page.request.delete(`/api/v1/folders/${folder}`);
  }
});

// The audit pass (lu-ici).

test("a double Enter in New folder makes one folder", async ({ page }) => {
  await signIn(page);
  const name = `Once ${Date.now()}`;
  // Each create answers slowly, so the second Enter lands while the first runs.
  await page.route("**/api/v1/folders", async (route) => {
    if (route.request().method() === "POST") await new Promise((r) => setTimeout(r, 400));
    await route.continue();
  });
  await page.goto("/");
  await page.getByRole("navigation", { name: "Library" }).getByRole("button", { name: "New folder" }).click();
  const dialog = page.getByRole("dialog", { name: "New folder" });
  const field = dialog.getByLabel("Name");
  await field.fill(name);
  await field.press("Enter");
  await field.press("Enter").catch(() => {});
  await expect(dialog).toBeHidden();
  const folders = (await (await page.request.get("/api/v1/library")).json()).folders as {
    id: number;
    name: string;
  }[];
  const made = folders.filter((f) => f.name === name);
  expect(made).toHaveLength(1);
  for (const f of made) await page.request.delete(`/api/v1/folders/${f.id}`);
});

test("Settings opens (a lazy page) and RSSHub keeps what is typed when another section saves", async ({
  page,
}) => {
  await signIn(page);
  await page.goto("/");
  await page.goto("/settings/server");
  const rsshub = page.getByRole("region", { name: /^RSSHub/ });
  const address = rsshub.getByLabel("Instance address");
  await address.fill("https://rsshub.example.org");
  // The key field never takes the sign-in password.
  await expect(rsshub.getByLabel("Access key").first()).toHaveAttribute("autocomplete", "new-password");
  const refresh = page.getByRole("region", { name: /^Refreshing/ });
  await refresh.getByRole("button", { name: "Save" }).click();
  await expect(refresh.getByText("Saved. It applies now.")).toBeVisible();
  await expect(address).toHaveValue("https://rsshub.example.org");
});

test("Settings search finds a setting on another tab and opens its section", async ({ page }) => {
  await signIn(page);
  await page.goto("/settings/account");
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await expect(search).toBeVisible();
  // `/` jumps to the search.
  await page.keyboard.press("/");
  await expect(search).toBeFocused();
  await search.fill("accent");
  const results = page.getByRole("list", { name: "Matching settings" });
  const look = results.getByRole("button", { name: /Look/ });
  await expect(look).toContainText("Accent colour");
  await look.click();
  await expect(page).toHaveURL(/\/settings\/appearance$/);
  await expect(search).toHaveValue("");
  // The section is on screen, marked for a moment, with the focus on its heading.
  const section = page.getByRole("region", { name: /^Look/ });
  await expect(section).toBeInViewport();
  await expect(section.getByRole("heading", { name: /^Look/ })).toBeFocused();
  // Escape clears; nothing found says so; Enter opens the first result.
  await search.fill("zzz no such thing");
  await expect(page.getByText("No settings match “zzz no such thing”.")).toBeVisible();
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await search.fill("rsshub");
  await search.press("Enter");
  await expect(page).toHaveURL(/\/settings\/(library|server)$/);
});

test("a list is fetched ahead while the pointer rests on its link: opening it asks for nothing more", async ({
  page,
}) => {
  await signIn(page);
  const { feed } = await gazette(page);
  await page.goto("/");
  const link = page.locator(`.sidebar a[href="/feed/${feed}"]`).first();
  await expect(link).toBeVisible();
  const listRequests = () => {
    const seen: string[] = [];
    page.on("request", (r) => {
      const url = new URL(r.url());
      if (url.pathname === "/api/v1/entries" && url.searchParams.get("feed_id") === String(feed))
        seen.push(r.url());
    });
    return seen;
  };
  const seen = listRequests();
  // Resting on the link fetches its first page once…
  await link.hover();
  await expect.poll(() => seen.length).toBe(1);
  await page.waitForTimeout(300);
  // …and opening it shows that page without asking again.
  await link.click();
  await expect(page).toHaveURL(new RegExp(`/feed/${feed}$`));
  await expect(
    page.getByRole("region", { name: "Entries" }).getByText("First story", { exact: true }),
  ).toBeVisible();
  await page.waitForTimeout(500);
  expect(seen.length).toBe(1);
});
