import { expect, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// One account through the whole core reader, in order: the server starts
// with an empty database.
test.describe.configure({ mode: "serial" });

const USERNAME = "admin";
const PASSWORD = "correct horse battery";
const mod = process.platform === "darwin" ? "Meta" : "Control";

test("first run: create the admin account", async ({ page }) => {
  await page.goto("/");
  await expect(page).toHaveURL(/\/signup$/);
  await expect(page.getByRole("heading", { name: "Set up Lumen" })).toBeVisible();
  await page.getByLabel("Name", { exact: true }).fill("Admin");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password", { exact: true }).fill(PASSWORD);
  await page.getByLabel("Password again").fill(PASSWORD);
  await page.getByRole("button", { name: "Create admin account" }).click();
  await expect(page.getByText("You don't follow any feeds yet.")).toBeVisible();
});

test.describe("signed in", () => {
  test.beforeEach(async ({ page }) => {
    await page.goto("/login");
    await page.getByLabel("Username").fill(USERNAME);
    await page.getByLabel("Password").fill(PASSWORD);
    await page.getByRole("button", { name: "Sign in" }).click();
    await expect(page.getByRole("navigation", { name: "Library" })).toBeVisible();
  });

  test("discover, subscribe and read", async ({ page }) => {
    await page.getByRole("button", { name: "Add a feed" }).first().click();
    const dialog = page.getByRole("dialog", { name: "Add a feed" });
    await dialog.getByLabel(/Web page/).fill(`http://127.0.0.1:${FEED_PORT}/`);
    await dialog.getByRole("button", { name: "Find feeds" }).click();
    await expect(dialog.getByText("E2E Gazette")).toBeVisible();
    await dialog.getByRole("button", { name: "Subscribe" }).click();
    await expect(page).toHaveURL(/\/feed\/\d+$/);

    // The first fetch runs in the background; its entries arrive live.
    const list = page.getByRole("region", { name: "Entries" });
    await expect(async () => {
      const button = page.getByRole("button", { name: /new entr/i });
      if (await button.isVisible()) await button.click();
      else await page.reload();
      await expect(list.getByText("Second story", { exact: true })).toBeVisible({ timeout: 2000 });
    }).toPass({ timeout: 20_000 });
    await expect(
      page.getByRole("navigation", { name: "Library" }).getByRole("link", { name: /E2E Gazette/ }),
    ).toContainText("2");

    await list.getByText("First story", { exact: true }).click();
    const reader = page.getByRole("region", { name: "Reader" });
    await expect(reader.getByRole("heading", { name: "First story" })).toBeVisible();
    await expect(reader.getByText("Hello from the first story.")).toBeVisible();
    // Opening it marked it read.
    await expect(
      page.getByRole("navigation", { name: "Library" }).getByRole("link", { name: /E2E Gazette/ }),
    ).toContainText("1");
  });

  test("keyboard: next entry, star, go to starred", async ({ page }) => {
    await page
      .getByRole("navigation", { name: "Library" })
      .getByRole("link", { name: /E2E Gazette/ })
      .click();
    const list = page.getByRole("region", { name: "Entries" });
    await expect(list.getByText("Second story", { exact: true })).toBeVisible();
    await page.keyboard.press("j");
    const reader = page.getByRole("region", { name: "Reader" });
    await expect(reader.getByRole("heading")).toBeVisible();
    const title = (await reader.getByRole("heading").textContent())?.trim() ?? "";
    await page.keyboard.press("s");
    await expect(reader.getByRole("button", { name: "Remove star" })).toBeVisible();
    await page.keyboard.press("g");
    await page.keyboard.press("s");
    await expect(page).toHaveURL(/\/starred/);
    await expect(
      page.getByRole("region", { name: "Entries" }).getByText(title, { exact: true }),
    ).toBeVisible();
  });

  test("command palette and language", async ({ page }) => {
    await page.keyboard.press(`${mod}+k`);
    const palette = page.getByRole("dialog", { name: "Command palette" });
    await palette.getByRole("combobox").fill("settings");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/\/settings/);
    await page.getByRole("link", { name: "Appearance" }).click();
    // Languages are a row of cells (radios drawn as cells).
    const language = (name: string) =>
      page.locator("label", { has: page.getByRole("radio", { name, exact: true }) }).click();
    await language("日本語");
    await expect(page.getByRole("link", { name: "閲覧に戻る" })).toBeVisible();
    await language("English");
    await expect(page.getByRole("link", { name: "Back to reading" })).toBeVisible();
  });

  test("OPML export, devices and sign out", async ({ page }) => {
    const opml = await page.request.get("/api/v1/opml");
    expect(opml.ok()).toBe(true);
    expect(await opml.text()).toContain(`127.0.0.1:${FEED_PORT}/feed.xml`);

    await page.goto("/settings/devices");
    await expect(page.getByText("this device")).toBeVisible();

    await page.goto("/settings/account");
    await page.getByRole("button", { name: "Sign out" }).click();
    await expect(page).toHaveURL(/\/login$/);
    await page.goto("/");
    await expect(page).toHaveURL(/\/login$/);
  });

  test("phone: the sidebar is a drawer and the reader takes the screen", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 800 });
    const sidebar = page.getByRole("navigation", { name: "Library" });
    await expect(sidebar).not.toBeInViewport();
    await page.getByRole("button", { name: "Open the menu" }).click();
    await expect(sidebar).toBeInViewport();
    await sidebar.getByRole("link", { name: /E2E Gazette/ }).click();
    await expect(sidebar).not.toBeInViewport();
    await page.getByText("First story", { exact: true }).click();
    const reader = page.getByRole("region", { name: "Reader" });
    await expect(reader.getByRole("heading", { name: "First story" })).toBeInViewport();
    await expect(page.getByRole("region", { name: "Entries" })).toBeHidden();
    // Phones have no reader toolbar: Back is on the bar along the bottom
    // (ReadingBar, 6d0b528, lu-hpw.6).
    await page.getByRole("navigation", { name: "Actions" }).getByRole("button", { name: "Back" }).click();
    await expect(page.getByRole("region", { name: "Entries" })).toBeVisible();
  });

  test("admin can create an invite", async ({ page }) => {
    await page.goto("/settings/server");
    await page.getByPlaceholder("Who is it for? (optional)").fill("A friend");
    await page.getByRole("button", { name: "Create invite" }).click();
    await expect(page.getByTestId("once-secret")).not.toBeEmpty();
    await expect(page.getByText("A friend")).toBeVisible();
  });
});
