import { expect, type Page, test } from "@playwright/test";

// Phones (the 700px layout, lu-hpw): every control in thumb reach at the
// bottom, in the corner of the hand the layout is set for (the sidebar's
// side), and nothing wider than the screen. Runs in the `phone` project
// (iPhone 15, WebKit) after the desktop specs, which leave the admin and
// the E2E Gazette behind.
test.describe.configure({ mode: "serial" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";

async function signIn(page: Page) {
  const res = await page.request.post("/api/v1/auth/login", {
    data: { username: USERNAME, password: PASSWORD },
  });
  expect(res.ok()).toBe(true);
}

/** This device's hand: the phone's own sidebar side (lib/prefs.ts). */
async function useSide(page: Page, side: "left" | "right") {
  await page.addInitScript((s) => localStorage.setItem("lumen.phoneSidebarSide", JSON.stringify(s)), side);
}

async function openList(page: Page) {
  await page.goto("/");
  await expect(page.locator(".phone-head")).toBeVisible();
  await page.locator(".entry-row, .pane-center").first().waitFor();
}

/** Controls (not list content) whose top is in the upper 45% of the screen. */
function controlsUpTop(page: Page) {
  return page.evaluate(() => {
    const out: string[] = [];
    for (const el of document.querySelectorAll<HTMLElement>(
      "button, a[href], input, select, [role=button]",
    )) {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0 || getComputedStyle(el).visibility === "hidden") continue;
      if (el.closest(".timeline-scroll, .sidebar, .drawer-scrim, .menu, .dialog-body")) continue;
      if (r.top < innerHeight * 0.45)
        out.push(el.getAttribute("aria-label") || el.textContent?.trim() || el.tagName);
    }
    return out;
  });
}

function sideways(page: Page) {
  return page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
}

/** Horizontal centre of an element, as a share of the screen's width. */
async function centreX(page: Page, selector: string) {
  const box = await page.locator(selector).first().boundingBox();
  const width = page.viewportSize()?.width ?? 1;
  return box ? (box.x + box.width / 2) / width : Number.NaN;
}

for (const side of ["right", "left"] as const) {
  test.describe(`${side} hand`, () => {
    test.beforeEach(async ({ page }) => {
      await signIn(page);
      await useSide(page, side);
    });

    test("the list has no controls at the top, and its buttons sit in the thumb's corner", async ({
      page,
    }) => {
      await openList(page);
      expect(await controlsUpTop(page)).toEqual([]);
      expect(await sideways(page)).toBeLessThanOrEqual(0);
      const feeds = await centreX(page, ".phone-head .phone-feeds");
      if (side === "right") expect(feeds).toBeGreaterThan(0.8);
      else expect(feeds).toBeLessThan(0.2);
      // The one bar, along the bottom (no tab bar on phones).
      const head = await page.locator(".phone-head").boundingBox();
      const height = page.viewportSize()?.height ?? 0;
      expect(head && Math.round(head.y + head.height)).toBeGreaterThanOrEqual(height - 1);
      await expect(page.locator(".view-strip, .phone-tabs")).toHaveCount(0);
    });

    test("the drawer lists every category, and a category's name opens it", async ({ page }) => {
      await page.goto("/view/0");
      await expect(page.locator(".phone-head")).toBeVisible();
      await page.getByRole("button", { name: "Open the menu" }).click();
      // Everything's groups, whatever list is open.
      expect(await page.locator(".sidebar .category-group").count()).toBeGreaterThan(1);
      await expect(page.locator(".sidebar .group-link.active")).toHaveCount(1);
      await page.locator(".sidebar .category-group[data-category='1'] .group-link").click();
      await expect(page).toHaveURL(/\/view\/1$/);
      await expect(page.locator(".reader-layout[data-drawer]")).toHaveCount(0);
      await page.getByRole("button", { name: "Open the menu" }).click();
      await expect(page.locator(".sidebar .category-group[data-category='1'] .group-link")).toHaveClass(
        /active/,
      );
    });

    test("More is a sheet at the bottom; Mark all read asks first", async ({ page }) => {
      await openList(page);
      await page.getByRole("button", { name: "More" }).click();
      const sheet = page.locator(".menu[data-sheet]");
      await expect(sheet).toBeVisible();
      const box = await sheet.boundingBox();
      const height = page.viewportSize()?.height ?? 0;
      expect(box && Math.round(box.y + box.height)).toBeGreaterThanOrEqual(height - 1);
      await page.getByRole("menuitem", { name: "Mark all as read" }).click();
      const ask = page.locator(".confirm-dialog");
      await expect(ask).toBeVisible();
      await ask.getByRole("button", { name: "Cancel" }).click();
      await expect(ask).toBeHidden();
    });

    test("search opens above the bar, at the bottom", async ({ page }) => {
      await openList(page);
      await page.getByRole("button", { name: "Search this list" }).click();
      const input = page.getByRole("searchbox").or(page.locator(".search-box input")).first();
      await expect(input).toBeVisible();
      const box = await input.boundingBox();
      const height = page.viewportSize()?.height ?? 0;
      expect(box?.y).toBeGreaterThan(height * 0.6);
    });

    test("the drawer opens from the thumb's side with its tools at the bottom", async ({ page }) => {
      await openList(page);
      await page.getByRole("button", { name: "Open the menu" }).click();
      const sidebar = page.locator(".reader-layout > .sidebar");
      await expect(sidebar).toBeVisible();
      const x = await centreX(page, ".reader-layout > .sidebar");
      if (side === "right") expect(x).toBeGreaterThan(0.5);
      else expect(x).toBeLessThan(0.5);
      const tools = await page.locator(".sidebar-tools").boundingBox();
      const height = page.viewportSize()?.height ?? 0;
      expect(tools?.y).toBeGreaterThan(height * 0.7);
      // Thumb-size targets in the drawer.
      const small = await page.evaluate(
        () =>
          [...document.querySelectorAll<HTMLElement>(".sidebar button, .sidebar a[href]")]
            .map((el) => el.getBoundingClientRect())
            .filter((r) => r.width > 0 && r.height > 0 && (r.height < 43.5 || r.width < 27.5)).length,
      );
      expect(small).toBe(0);
    });

    test("dialogs are sheets with the close button in the thumb's corner", async ({ page }) => {
      await openList(page);
      await page.getByRole("button", { name: "Open the menu" }).click();
      await page.locator(".sidebar-tools button").first().click();
      const dialog = page.locator("dialog.add-feed-dialog");
      await expect(dialog).toBeVisible();
      const box = await dialog.boundingBox();
      const height = page.viewportSize()?.height ?? 0;
      expect(box && Math.round(box.y + box.height)).toBeGreaterThanOrEqual(height - 1);
      const close = await centreX(page, "dialog.add-feed-dialog .dialog-head .icon-button");
      if (side === "right") expect(close).toBeGreaterThan(0.8);
      else expect(close).toBeLessThan(0.2);
      await dialog.locator(".dialog-head .icon-button").click();
      await expect(dialog).toBeHidden();
    });
  });
}

test("Settings and an open entry don't run off the side", async ({ page }) => {
  await signIn(page);
  for (const path of ["/settings", "/settings/account", "/settings/appearance", "/settings/about"]) {
    await page.goto(path);
    await page.waitForLoadState("networkidle");
    expect(await sideways(page), path).toBeLessThanOrEqual(0);
  }
  await openList(page);
  const row = page.locator(".entry-row").first();
  if (await row.count()) {
    await row.click();
    await expect(page.locator(".reader-layout[data-reading]")).toBeVisible();
    expect(await sideways(page)).toBeLessThanOrEqual(0);
  }
});
