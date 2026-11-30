import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Media views, full text and search, as a signed-in admin. Runs after
// 1-reader.spec.ts (which creates the account); works on its own too.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  if (meta.setup_required) {
    await page.request.post("/api/v1/auth/signup", { data: { email: EMAIL, password: PASSWORD } });
  } else {
    await page.request.post("/api/v1/auth/login", { data: { email: EMAIL, password: PASSWORD } });
  }
}

/** Subscribes (if needed) and waits until the feed has entries. */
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

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test("pictures: a grid of tiles and a lightbox", async ({ page }) => {
  await follow(page, "/photos.xml", 2);
  await page.goto("/view/2");
  const tile = page.getByRole("button", { name: "Sunrise" });
  await expect(tile).toBeVisible();
  await expect(tile).toContainText("2");
  await tile.click();
  const box = page.getByRole("dialog", { name: "Media viewer" });
  await expect(box).toBeVisible();
  await expect(box.getByText("1 / 2")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(box.getByText("2 / 2")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(box).toBeHidden();
});

test("audio: a grid of episodes; the play button plays, the title opens notes and transcript", async ({
  page,
}) => {
  await follow(page, "/podcast.xml", 4);
  await page.goto("/view/4");
  const tile = page
    .getByRole("region", { name: "Entries" })
    .locator(".tile.audio", { hasText: "Episode one" });
  await expect(tile).toBeVisible();
  // Every cover is the same 16:9 frame, as videos are (ADR 0022).
  const frame = await tile.locator(".tile-frame").boundingBox();
  expect(Math.abs((frame?.width ?? 0) / (frame?.height ?? 1) - 16 / 9)).toBeLessThan(0.05);
  // The play button plays it in the player.
  await tile.getByRole("button", { name: "Play episode" }).click();
  const player = page.getByRole("region", { name: "Podcast player" });
  await expect(player.getByText("Episode one")).toBeVisible();
  await player.getByRole("button", { name: "Close the player" }).click();
  await expect(player).toBeHidden();

  // The title opens it over the grid: show notes first, the transcript in
  // its own tab (legacy reader.rs:570-575). The article can re-render as the
  // entry is marked read: click until the tab sticks.
  await tile.getByRole("button", { name: "Episode one" }).click();
  const look = page.getByRole("dialog", { name: "Quick look" });
  const tab = look.getByRole("tab", { name: "Transcript" });
  await expect(async () => {
    await tab.click();
    await expect(tab).toHaveAttribute("aria-selected", "true", { timeout: 1000 });
  }).toPass({ timeout: 10_000 });
  const transcript = look.getByRole("region", { name: "Transcript" });
  // The server fetches the transcript from the feed's host on first request.
  await expect(transcript.getByText("Welcome to the show.")).toBeVisible({ timeout: 15_000 });
  await expect(transcript.getByText("Ana:")).toBeVisible();
  // Played a moment from the tile: it may offer to resume.
  await look.getByRole("button", { name: /^(Play episode|Resume)/ }).click();
  await expect(player.getByText("Episode one")).toBeVisible();
  // Quick look is a dialog over everything: close it to reach the player.
  await page.keyboard.press("Escape");
  await expect(look).toBeHidden();
  await player.getByRole("button", { name: "Close the player" }).click();
  await expect(player).toBeHidden();
});

test("social: posts are read in the list", async ({ page }) => {
  await follow(page, "/social.xml", 1);
  await page.goto("/view/1");
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("Posting from the e2e social feed.")).toBeVisible();
});

test("full text replaces the teaser", async ({ page }) => {
  await follow(page, "/blog.xml", 0);
  await page.goto("/");
  await page.getByText("A long read", { exact: true }).click();
  const reader = page.getByRole("region", { name: "Reader" });
  await expect(reader.getByText("Just the teaser.")).toBeVisible();
  await reader.getByRole("button", { name: "Load the full article" }).click();
  await expect(reader.getByText("The whole article continues here").first()).toBeVisible();
  await reader.getByRole("button", { name: "Show the feed's text" }).click();
  await expect(reader.getByText("Just the teaser.")).toBeVisible();
});

test("search narrows the list, in English and Chinese", async ({ page }) => {
  await follow(page, "/social.xml", 1);
  await page.goto("/");
  await page.keyboard.press("/");
  const box = page.getByRole("searchbox", { name: "Search this list" });
  await box.fill("long read");
  const list = page.getByRole("region", { name: "Entries" });
  await expect(list.getByText("A long read", { exact: true })).toBeVisible();
  await expect(list.getByText("Episode one", { exact: true })).toBeHidden();
  await expect(page).toHaveURL(/q=long/);
  await box.fill("世界");
  await expect(list.getByText("你好世界", { exact: true })).toBeVisible();
  await box.press("Escape");
  await expect(page).not.toHaveURL(/q=/);
});

test("grid or list: each category's own layout, or rows beside the reader (ADR 0022)", async ({ page }) => {
  await follow(page, "/photos.xml", 2);
  await follow(page, "/clips.xml", 3);
  await follow(page, "/social.xml", 1);
  const list = page.getByRole("region", { name: "Entries" });
  const reader = page.getByRole("region", { name: "Reader" });
  const toggle = page.locator(".layout-toggle");
  const listed = async () =>
    ((await (await page.request.get("/api/v1/account/preferences")).json()).prefs.listCategories ??
      []) as number[];
  try {
    // Pictures: masonry without captions, filling the area.
    await page.goto("/view/2");
    await expect(list.locator(".tile.picture").first()).toBeVisible();
    await expect(list.locator(".tile-caption")).toHaveCount(0);
    await expect(reader).toBeHidden();
    await expect(toggle).toHaveAccessibleName("Show as a list");
    // As a list: rows with their text, the reader beside them; saved to the account.
    await toggle.click();
    await expect(list.locator(".entry-row").first()).toBeVisible();
    await expect(list.locator(".tile.picture")).toHaveCount(0);
    await expect(reader).toBeVisible();
    await expect(toggle).toHaveAccessibleName("Show as a grid");
    await expect.poll(listed).toContain(2);
    await toggle.click();
    await expect(list.locator(".tile.picture").first()).toBeVisible();

    // Videos: the grid, or rows.
    await page.goto("/view/3");
    await expect(list.locator(".tile.video").first()).toBeVisible();
    await toggle.click();
    await expect(list.locator(".entry-row").first()).toBeVisible();
    await expect(reader).toBeVisible();
    await toggle.click();
    await expect(list.locator(".tile.video").first()).toBeVisible();

    // Social: posts, or rows beside the reader.
    await page.goto("/view/1");
    await expect(list.locator(".social-card").first()).toBeVisible();
    await toggle.click();
    await expect(list.locator(".entry-row").first()).toBeVisible();
    await expect(reader).toBeVisible();
    await expect(toggle).toHaveAccessibleName("Show as posts");
    await toggle.click();
    await expect(list.locator(".social-card").first()).toBeVisible();
    await expect.poll(listed).toEqual([]);

    // Articles has no other layout: no button.
    await page.goto("/view/0");
    await expect(list).toBeVisible();
    await expect(toggle).toHaveCount(0);
  } finally {
    const doc = await (await page.request.get("/api/v1/account/preferences")).json();
    await page.request.put("/api/v1/account/preferences", {
      data: { version: doc.version, prefs: { ...doc.prefs, listCategories: [] } },
    });
  }
});

test("grid tiles as cards: a setting, and the tile lifts under the pointer", async ({ page }) => {
  await follow(page, "/clips.xml", 3);
  const choose = async (name: "Card" | "Subtle") => {
    await page.goto("/settings/appearance");
    const setting = page.getByRole("group", { name: "Grid tiles" });
    // A radio drawn as a cell: people click the cell.
    await setting.locator("label", { has: page.getByRole("radio", { name, exact: true }) }).click();
    await expect(setting.getByRole("radio", { name, exact: true })).toBeChecked();
  };
  try {
    await choose("Card");
    await expect(page.locator("html")).toHaveAttribute("data-tile-hover", "card");
    await page.goto("/view/3");
    const wrap = page
      .locator(".tile-wrap")
      .filter({ has: page.locator(".tile.video") })
      .first();
    await expect(wrap).toBeVisible();
    await wrap.hover();
    // Lifted (a transform on the card), unless motion is reduced.
    await expect.poll(() => wrap.evaluate((el) => getComputedStyle(el).transform)).not.toBe("none");
  } finally {
    await choose("Subtle");
    await expect(page.locator("html")).not.toHaveAttribute("data-tile-hover", "card");
  }
});
