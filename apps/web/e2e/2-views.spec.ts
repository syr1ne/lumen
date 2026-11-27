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

test("audio: play button, transcript and the player bar", async ({ page }) => {
  await follow(page, "/podcast.xml", 4);
  await page.goto("/view/4");
  await page.getByText("Episode one", { exact: true }).click();
  const reader = page.getByRole("region", { name: "Reader" });
  // Show notes first; the transcript has its own tab (legacy reader.rs:570-575).
  // The article can re-render as the entry is marked read: click until the tab sticks.
  const tab = reader.getByRole("tab", { name: "Transcript" });
  await expect(async () => {
    await tab.click();
    await expect(tab).toHaveAttribute("aria-selected", "true", { timeout: 1000 });
  }).toPass({ timeout: 10_000 });
  const transcript = reader.getByRole("region", { name: "Transcript" });
  // The server fetches the transcript from the feed's host on first request.
  await expect(transcript.getByText("Welcome to the show.")).toBeVisible({ timeout: 15_000 });
  await expect(transcript.getByText("Ana:")).toBeVisible();
  await reader.getByRole("button", { name: "Play episode" }).click();
  const player = page.getByRole("region", { name: "Podcast player" });
  await expect(player).toBeVisible();
  await expect(player.getByText("Episode one")).toBeVisible();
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
