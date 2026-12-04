import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Media views, full text and search, as a signed-in admin. Runs after
// 1-reader.spec.ts (which creates the account); works on its own too.
test.describe.configure({ mode: "serial" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";
const BASE = `http://127.0.0.1:${FEED_PORT}`;

async function signIn(page: Page) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  if (meta.setup_required) {
    await page.request.post("/api/v1/auth/signup", { data: { username: USERNAME, password: PASSWORD } });
  } else {
    await page.request.post("/api/v1/auth/login", { data: { username: USERNAME, password: PASSWORD } });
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

test("list rows are one height, never overlap, and their text fits", async ({ page }) => {
  await follow(page, "/rows.xml", 0);
  await follow(page, "/channel.xml", 3);
  await follow(page, "/podcast.xml", 4);
  await follow(page, "/sounds.xml", 4);
  const list = page.getByRole("region", { name: "Entries" });
  const toggle = page.locator(".layout-toggle");
  /** The rows on screen, top to bottom: where they are, and whether their text is cut. */
  const rows = () =>
    list.locator(".virtual-row").evaluateAll((els) =>
      els
        .map((el) => {
          const r = el.getBoundingClientRect();
          const row = el.querySelector<HTMLElement>(".entry-row");
          return {
            top: r.top,
            bottom: r.bottom,
            height: r.height,
            header: !!el.querySelector(".date-header"),
            cut: row ? row.scrollHeight > row.clientHeight + 1 : false,
            summary: !!el.querySelector(".entry-summary"),
          };
        })
        .sort((a, b) => a.top - b.top),
    );
  /** Every entry row `height` tall, at least `least` of them, none overlapping, none cut. */
  const allOf = async (height: number, least = 3) => {
    await expect(list.locator(".entry-row").first()).toBeVisible();
    const rs = await rows();
    expect(rs.filter((r) => !r.header).length).toBeGreaterThanOrEqual(least);
    for (const [i, r] of rs.entries()) {
      if (!r.header) expect(Math.abs(r.height - height)).toBeLessThan(0.5);
      expect(r.cut).toBe(false);
      if (i > 0) expect(r.top).toBeGreaterThanOrEqual((rs[i - 1]?.bottom ?? 0) - 0.5);
    }
    return rs;
  };
  try {
    // Articles: every row one height, whatever its title and summary. The
    // heights are the virtualizer's (timeline/measure.ts LIST_ROW,
    // VIDEO_LIST_ROW, AUDIO_ROW), 8 px shorter since the tighter padding
    // (4ac0c9f, lu-0zj); `cut` checks the text still fits in them.
    const lib = await (await page.request.get("/api/v1/library")).json();
    const sub = lib.subscriptions.find((s: { url: string }) => s.url === `${BASE}/rows.xml`);
    await page.goto(`/feed/${sub.feed_id}`);
    await expect(list.getByText("Row 1", { exact: true })).toBeVisible();
    await allOf(122);
    // Opening one marks it read and the list is fetched again: still one height.
    await list.getByText("Row 3", { exact: true }).click();
    await expect(page).toHaveURL(/entry=/);
    await allOf(122);
    await page.goto("/view/0");
    await allOf(122);

    // Videos as a list: shorter rows, titles only.
    await page.goto("/view/3");
    await expect(list.locator(".tile.video").first()).toBeVisible();
    await toggle.click();
    const videos = await allOf(86);
    expect(videos.some((r) => r.summary)).toBe(false);
    await toggle.click();
    await expect(list.locator(".tile.video").first()).toBeVisible();

    // Audio as a list: its rows have the episode's line too.
    await page.goto("/view/4");
    await expect(list.locator(".tile.audio").first()).toBeVisible();
    await toggle.click();
    await allOf(154, 2);
  } finally {
    const doc = await (await page.request.get("/api/v1/account/preferences")).json();
    await page.request.put("/api/v1/account/preferences", {
      data: { version: doc.version, prefs: { ...doc.prefs, listCategories: [] } },
    });
  }
});

test("grid cards tilt over their plate and lift, long titles scroll; a switch keeps them still (ADR 0022)", async ({
  page,
}) => {
  await follow(page, "/channel.xml", 3);
  const setMotion = async (on: boolean) => {
    await page.goto("/settings/appearance");
    const row = page.getByRole("switch", { name: "Animate grid tiles" });
    if ((await row.getAttribute("aria-checked")) !== String(on)) await row.click();
    await expect(row).toHaveAttribute("aria-checked", String(on));
  };
  const card = page
    .locator(".tile-wrap[data-card]")
    .filter({ hasText: "Channel video 1 with a title long enough to wrap" });
  const tile = card.locator(".tile.video");
  const title = card.locator(".tile-title");
  const hoverCorner = async () => {
    const box = await card.boundingBox();
    if (!box) throw new Error("no card");
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width * 0.2, box.y + box.height * 0.2, { steps: 5 });
  };
  try {
    // On (the default): the card tilts and lifts, and its long title scrolls.
    await page.goto("/view/3");
    await expect(card).toBeVisible();
    await hoverCorner();
    await expect.poll(() => tile.evaluate((el) => getComputedStyle(el).transform)).not.toBe("none");
    await expect(card).toHaveAttribute("data-tilting", "");
    await expect(title).toHaveClass(/scrolling/);
    await page.mouse.move(0, 0);
    await expect(title).not.toHaveClass(/scrolling/);

    // Off: the same cards, still.
    await setMotion(false);
    await expect(page.locator("html")).toHaveAttribute("data-grid-still", "");
    await page.goto("/view/3");
    await expect(card).toBeVisible();
    await hoverCorner();
    await expect(card).not.toHaveAttribute("data-tilting", "");
    await expect(title).not.toHaveClass(/scrolling/);
    expect(await tile.evaluate((el) => getComputedStyle(el).transform)).toBe("none");
  } finally {
    await setMotion(true);
    await expect(page.locator("html")).not.toHaveAttribute("data-grid-still", "");
  }
});
