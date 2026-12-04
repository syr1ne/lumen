import { type BrowserContext, expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// The podcast player's server-synced resume and the lightbox's keys and
// swipes. Runs after 1-reader.spec.ts (which creates the account); works on
// its own too.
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

/**
 * Audio as a list (ADR 0022), where an episode opens in the reader beside
 * it; the grid is its own spec (2-views). Put back after these tests.
 */
async function audioAsList(page: Page) {
  await page.goto("/view/4");
  const toggle = page.locator(".layout-toggle");
  await expect(toggle).toBeVisible();
  if ((await toggle.getAttribute("aria-label")) === "Show as a list") await toggle.click();
  await expect(toggle).toHaveAccessibleName("Show as a grid");
}

/** Opens the Audio view as a list and the quiet episode in the reader. */
async function openEpisode(page: Page) {
  await audioAsList(page);
  await page.getByText("Quiet hour", { exact: true }).click();
  return page.getByRole("region", { name: "Reader" });
}

const playbackSaved = (page: Page) =>
  page.waitForResponse((r) => /\/entries\/\d+\/playback$/.test(r.url()) && r.request().method() === "PUT");

test.beforeEach(async ({ page }) => {
  await signIn(page);
});

test.afterAll(async ({ browser }) => {
  const page = await browser.newPage();
  await signIn(page);
  const doc = await (await page.request.get("/api/v1/account/preferences")).json();
  const listCategories = ((doc.prefs.listCategories ?? []) as number[]).filter((c) => c !== 4);
  await page.request.put("/api/v1/account/preferences", {
    data: { version: doc.version, prefs: { ...doc.prefs, listCategories } },
  });
  await page.close();
});

test("podcast: seek, then resume on reload and on another device", async ({ page, browser, baseURL }) => {
  await follow(page, "/sounds.xml", 4);
  const reader = await openEpisode(page);
  await reader.getByRole("button", { name: "Play episode" }).click();
  const player = page.getByRole("region", { name: "Podcast player" });
  await expect(player.getByText("Quiet hour")).toBeVisible();
  // The file's length is known once its metadata loads.
  await expect(player.getByText("−1:00").or(player.getByText("−0:59"))).toBeVisible();
  await player.getByRole("button", { name: "Pause" }).click();
  const saved = playbackSaved(page);
  await player.getByRole("slider", { name: "Position" }).fill("20");
  expect((await saved).ok()).toBe(true);
  await expect(player.getByText("0:20", { exact: true })).toBeVisible();

  // Reloading resumes from the account's position.
  await page.reload();
  const again = await openEpisode(page);
  await expect(again.getByRole("button", { name: "Resume from 0:20" })).toBeVisible();

  // So does a second browser (another device).
  let other: BrowserContext | undefined;
  try {
    other = await browser.newContext({ ...(baseURL ? { baseURL } : {}), locale: "en-US" });
    const page2 = await other.newPage();
    await signIn(page2);
    const reader2 = await openEpisode(page2);
    await reader2.getByRole("button", { name: "Resume from 0:20" }).click();
    const player2 = page2.getByRole("region", { name: "Podcast player" });
    await expect(player2.locator(".player-time").first()).toHaveText(/^0:2\d$/);
    await player2.getByRole("button", { name: "Pause" }).click();

    // Near the end counts as played: the list says so.
    const done = playbackSaved(page2);
    await player2.getByRole("slider", { name: "Position" }).fill("58");
    expect((await done).ok()).toBe(true);
    const list = page2.getByRole("region", { name: "Entries" });
    await expect(list.getByText("Played", { exact: true })).toBeVisible();
    await player2.getByRole("button", { name: "Close the player" }).click();
  } finally {
    await other?.close();
  }

  // Played episodes start over.
  await page.reload();
  const third = await openEpisode(page);
  await expect(third.getByRole("button", { name: "Play episode" })).toBeVisible();
  await expect(third.getByText("Played", { exact: true })).toBeVisible();
});

test("player keys: space plays and pauses from the list", async ({ page }) => {
  await follow(page, "/sounds.xml", 4);
  await openEpisode(page);
  await page.getByRole("region", { name: "Entries" }).click({ position: { x: 5, y: 5 } });
  await page.keyboard.press("Space");
  const player = page.getByRole("region", { name: "Podcast player" });
  await expect(player.getByRole("button", { name: "Pause" })).toBeVisible();
  await page.keyboard.press("Space");
  await expect(player.getByRole("button", { name: "Play", exact: true })).toBeVisible();
  await player.getByRole("button", { name: "Close the player" }).click();
});

test("lightbox: keys, zoom and touch swipes between pictures", async ({ page }) => {
  await follow(page, "/photos.xml", 2);
  await page.goto("/view/2");
  await page.getByRole("button", { name: "Sunrise" }).click();
  const box = page.getByRole("dialog", { name: "Media viewer" });
  await expect(box.getByText("1 / 2")).toBeVisible();
  await expect(box.getByText("Sunrise")).toBeVisible();
  await page.keyboard.press("l");
  await expect(box.getByText("2 / 2")).toBeVisible();
  await page.keyboard.press("h");
  await expect(box.getByText("1 / 2")).toBeVisible();

  // Zoom keys and the fit button.
  await page.keyboard.press("+");
  await expect(box.getByRole("button", { name: "Fit to screen" })).toHaveText("150%");
  await page.keyboard.press("0");
  await expect(box.getByRole("button", { name: "Fit to screen" })).toHaveText("100%");

  // Space steps from the picture, but presses a button that has the focus.
  await page.keyboard.press("Space");
  await expect(box.getByText("2 / 2")).toBeVisible();
  await page.keyboard.press("h");
  await page.keyboard.press("+");
  await box.getByRole("button", { name: "Fit to screen" }).focus();
  await page.keyboard.press("Space");
  await expect(box.getByRole("button", { name: "Fit to screen" })).toHaveText("100%");
  await expect(box.getByText("1 / 2")).toBeVisible();

  // A sideways touch swipe moves to the next picture and back.
  const stage = box.locator(".lb-stage");
  const swipe = async (from: number, to: number) => {
    const at = { pointerId: 7, pointerType: "touch", isPrimary: true, clientY: 400 };
    await stage.dispatchEvent("pointerdown", { ...at, clientX: from });
    await stage.dispatchEvent("pointermove", { ...at, clientX: (from + to) / 2 });
    await stage.dispatchEvent("pointerup", { ...at, clientX: to });
  };
  await swipe(700, 450);
  await expect(box.getByText("2 / 2")).toBeVisible();
  await swipe(450, 700);
  await expect(box.getByText("1 / 2")).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(box).toBeHidden();
});
