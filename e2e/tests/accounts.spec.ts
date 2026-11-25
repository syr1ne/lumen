import { expect, test } from "@playwright/test";
import { ADMIN, ready, seed, subscribe } from "./helpers";

test.describe("signed out", () => {
  test.use({ storageState: { cookies: [], origins: [] } });

  test("the app asks to sign in and rejects a wrong password", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByRole("heading", { name: "Sign in to Lumen" })).toBeVisible();
    await expect(page.locator(".app")).toHaveCount(0);
    await page.getByLabel("Email").fill(ADMIN.email);
    await page.getByLabel("Password").fill("not the password");
    await page.getByRole("button", { name: "Sign in" }).click();
    await expect(page.getByRole("alert")).toContainText("don't match");
    await page.getByLabel("Password").fill(ADMIN.password);
    await page.getByRole("button", { name: "Sign in" }).click();
    await ready(page);
  });
});

test("users see only their own library; admins manage users", async ({ page, request, browser }) => {
  const s = seed();
  const feed = await subscribe(request, `/articles.xml?seed=${s}&n=2`);
  const bob = { email: `${s}@lumen.test`, password: "bob-password" };
  const added = await request.post("/api/admin/users", { data: { ...bob, name: "Bob" } });
  expect(added.ok(), await added.text()).toBeTruthy();

  // The admin sees Bob in Settings › Users.
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByRole("tab", { name: "Users" }).click();
  await expect(page.locator(".users li", { hasText: bob.email })).toBeVisible();

  // Bob signs in in his own browser: an empty library, no Users tab.
  const ctx = await browser.newContext({ storageState: { cookies: [], origins: [] } });
  const bobPage = await ctx.newPage();
  await bobPage.goto("/");
  await bobPage.getByLabel("Email").fill(bob.email);
  await bobPage.getByLabel("Password").fill(bob.password);
  await bobPage.getByRole("button", { name: "Sign in" }).click();
  await ready(bobPage);
  await expect(bobPage.getByRole("treeitem")).toHaveCount(0);
  const res = await bobPage.request.get(`/api/feeds/${feed.id}`);
  expect(res.status()).toBe(404);
  await bobPage.keyboard.press("ControlOrMeta+,");
  await expect(bobPage.getByRole("tab", { name: "Account" })).toBeVisible();
  await expect(bobPage.getByRole("tab", { name: "Users" })).toHaveCount(0);

  // Signing out returns to the sign-in screen.
  await bobPage.getByRole("tab", { name: "Account" }).click();
  await bobPage.getByRole("button", { name: "Sign out" }).click();
  await expect(bobPage.getByRole("heading", { name: "Sign in to Lumen" })).toBeVisible();
  await ctx.close();
});
