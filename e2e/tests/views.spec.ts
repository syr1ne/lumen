import { expect, test } from "@playwright/test";
import { entries, resetUi, seed, subscribe } from "./helpers";

test.afterEach(async ({ request }) => resetUi(request));

test("pictures: masonry, grid and the lightbox", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/pictures.xml?seed=${s}`, { view: "pictures" });
  await page.goto(`/pictures/feed/${feed.id}`);

  const tiles = page.locator(".picture-tile");
  await expect(tiles).toHaveCount(6);
  // Masonry: tiles keep their image proportions (a 48×64 image is taller than wide).
  const tall = tiles.filter({ hasText: `${s} picture 2` }).locator(".tile-media");
  const box = (await tall.boundingBox())!;
  expect(box.height).toBeGreaterThan(box.width);

  // The lightbox browses the whole stream; viewing marks entries read.
  await tiles.filter({ hasText: `${s} picture 1` }).click();
  await expect(page.locator(".lb-count")).toHaveText("1 / 6");
  await expect(page.locator(".lb-full.ready")).toBeVisible();
  // Opens fitted; zoom with keys, buttons, the wheel and double-click.
  const level = page.locator(".lb-zoom-level");
  await expect(level).toHaveText("100%");
  await page.keyboard.press("+");
  await expect(level).toHaveText("150%");
  await page.getByRole("button", { name: "Zoom in" }).click();
  await expect(level).toHaveText("225%");
  await page.keyboard.press("-");
  await expect(level).toHaveText("150%");
  await page.keyboard.press("0");
  await expect(level).toHaveText("100%");
  const stage = page.locator(".lb-stage");
  const img = (await page.locator(".lb-image").boundingBox())!;
  await page.mouse.move(img.x + img.width / 2, img.y + img.height / 2);
  await page.mouse.wheel(0, -400);
  await expect(level).not.toHaveText("100%");
  // Dragging pans the zoomed image instead of closing the viewer.
  await page.mouse.down();
  await page.mouse.move(img.x + img.width / 2 - 30, img.y + img.height / 2 - 20);
  await page.mouse.up();
  await expect(page.locator(".lightbox")).toBeVisible();
  await page.getByRole("button", { name: "Fit to screen" }).click();
  await expect(level).toHaveText("100%");
  await page.locator(".lb-full").dblclick();
  await expect(level).toHaveText("250%");
  await expect(stage).toHaveClass(/zoomed/);
  await page.keyboard.press("0");
  await page.keyboard.press("ArrowRight");
  await expect(page.locator(".lb-count")).toHaveText("2 / 6");
  await expect(page.getByRole("link", { name: "Download image" })).toHaveAttribute("href", /download=1/);
  await page.keyboard.press("Escape");
  await expect(page.locator(".lightbox")).toHaveCount(0);
  const read = (await entries(request, `feed_id=${feed.id}`)).filter((e) => e.read_at);
  expect(read.length).toBeGreaterThanOrEqual(2);

  // Switch to the square grid.
  await page.getByRole("button", { name: "Picture layout" }).click();
  const sq = (await tiles.first().locator(".tile-media").boundingBox())!;
  expect(Math.abs(sq.width - sq.height)).toBeLessThan(2);
});

test("social: post cards with a media grid", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/social.xml?seed=${s}`, { view: "social" });
  await page.goto(`/social/feed/${feed.id}`);
  const cards = page.locator(".social-card");
  await expect(cards).toHaveCount(3);
  const first = cards.filter({ hasText: `${s} post 1` });
  await expect(first.locator(".media-grid.g2 .media-tile")).toHaveCount(2);
  await first.locator(".media-tile").first().click();
  await expect(page.locator(".lb-count")).toHaveText("1 / 2");
  await page.keyboard.press("Escape");
  // Opening a post shows the social reader layout.
  await first.locator(".sc-content").click();
  await expect(page.locator(".social-head")).toBeVisible();
});

test("podcasts: play, pause, resume position and transcript", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/podcast.xml?seed=${s}`, { view: "audio" });
  const [ep] = await entries(request, `feed_id=${feed.id}`);
  await page.goto(`/audio/feed/${feed.id}`);

  const row = page.locator(".audio-row", { hasText: `${s} episode 1` });
  await row.locator("button.play-cover").click();
  const player = page.locator(".corner-player");
  await expect(player).toBeVisible();
  await expect(player.locator(".cp-title")).toHaveText(`${s} episode 1`);
  // Let it play past two seconds, then pause with Space.
  await expect(player.locator(".scrub .time").first()).toHaveText(/0:0[2-9]/, { timeout: 15_000 });
  await page.keyboard.press(" ");
  await expect(player.getByRole("button", { name: "Play", exact: true })).toBeVisible();

  // The position is saved on the server.
  await expect
    .poll(async () => (await (await request.get(`/api/entries/${ep.id}/playback`)).json())?.position_secs ?? 0)
    .toBeGreaterThan(1);

  // After a reload the episode offers to resume.
  await page.reload();
  await expect(page.locator(".audio-row", { hasText: `${s} episode 1` }).locator(".episode-state .left")).toBeVisible();
  await page.locator(".audio-row", { hasText: `${s} episode 1` }).locator(".entry-title").click();
  await expect(page.getByRole("button", { name: /Resume from 0:0\d/ })).toBeVisible();

  // Transcript: the current line by default, before playback the first one.
  await page.getByRole("tab", { name: "Transcript" }).click();
  const line = page.locator(".cue-stage .cue-line");
  await expect(line).toContainText("Welcome to the fixture show.");
  await expect(line.locator(".speaker")).toHaveText("Host");
  await expect(page.locator(".cue-stage")).toContainText("Line 1 of 3");

  // The full view: speakers, and clicking a line plays from there.
  await page.getByRole("button", { name: "Full transcript" }).click();
  const cues = page.locator(".cue");
  await expect(cues).toHaveCount(3);
  await expect(cues.first().locator(".speaker")).toHaveText("Host");
  await cues.nth(2).locator(".cue-time").click();
  await expect(page.locator(".corner-player .scrub .time").first()).toHaveText(/0:0[6-9]/, { timeout: 10_000 });
  await expect(cues.nth(2)).toHaveClass(/\bnow\b/);

  // Back to one line: it follows playback, and seeking moves it at once.
  await page.getByRole("button", { name: "Current line" }).click();
  await expect(line).toContainText("Let's talk about feeds.");
  await page.locator(".corner-player .scrub input[type=range]").evaluate((el: HTMLInputElement) => {
    el.value = "4";
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await expect(line).toContainText("Thanks for having me.", { timeout: 1_000 });
  expect((await (await request.get("/api/settings/ui")).json()).transcript_mode).toBe("line");
  await page.getByRole("button", { name: "Close player" }).click();
  await expect(page.locator(".corner-player")).toHaveCount(0);
});

test("wide mode opens entries in quick look", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/articles.xml?seed=${s}&n=3`);
  await page.goto(`/articles/feed/${feed.id}`);
  await expect(page.locator(".entry-row")).toHaveCount(3);
  await expect(page.locator(".reader")).toHaveCount(1);

  await page.keyboard.press("ControlOrMeta+k");
  await page.keyboard.type("wide mode");
  await page.keyboard.press("Enter");
  await expect(page.locator(".app.wide")).toBeVisible();
  await expect(page.locator(".app > .reader")).toHaveCount(0);

  await page.locator(".entry-row", { hasText: `${s} article 1` }).click();
  const peek = page.locator(".peek");
  await expect(peek).toBeVisible();
  await expect(peek.locator(".article-title")).toHaveText(`${s} article 1`);
  await page.keyboard.press("j");
  await expect(peek.locator(".article-title")).toHaveText(`${s} article 2`);
  await expect(page).toHaveURL(/\/entry\/\d+$/);
  await page.keyboard.press("Escape");
  await expect(peek).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(`/articles/feed/${feed.id}$`));
});
