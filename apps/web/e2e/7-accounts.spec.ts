import { readFile } from "node:fs/promises";
import { type APIRequestContext, expect, type Page, request, test } from "@playwright/test";

// Accounts and administration: change the sign-in email, API tokens, an
// admin resetting a user's password and disabling them, and the data
// export. Runs after the earlier specs, or on its own. It leaves the server
// as it found it (one account, the admin's own email), because feed fetches
// on 127.0.0.1 only work while the server has a single account.
test.describe.configure({ mode: "serial" });

const EMAIL = "admin@example.com";
const PASSWORD = "correct horse battery";
const BASE_URL = process.env.LUMEN_E2E_URL ?? "http://127.0.0.1:18080";

async function signIn(page: Page, email = EMAIL) {
  const meta = await (await page.request.get("/api/v1/meta")).json();
  const path = meta.setup_required ? "/api/v1/auth/signup" : "/api/v1/auth/login";
  const res = await page.request.post(path, { data: { email, password: PASSWORD } });
  expect(res.ok()).toBe(true);
}

/** Deletes the account with this email, if there is one. */
async function removeUser(page: Page, email: string) {
  const list = await (await page.request.get(`/api/v1/admin/users?q=${encodeURIComponent(email)}`)).json();
  for (const u of list.users ?? []) {
    if (u.email === email) await page.request.delete(`/api/v1/admin/users/${u.id}`);
  }
}

/** A second account, in its own cookie jar (the page keeps the admin's). */
async function otherUser(page: Page, email: string): Promise<APIRequestContext> {
  await removeUser(page, email);
  const invite = await (await page.request.post("/api/v1/admin/invites", { data: { note: "e2e" } })).json();
  const ctx = await request.newContext({
    baseURL: BASE_URL,
    extraHTTPHeaders: { "sec-fetch-site": "same-origin" },
  });
  const res = await ctx.post("/api/v1/auth/signup", {
    data: { email, password: PASSWORD, invite_code: invite.code },
  });
  expect(res.ok()).toBe(true);
  return ctx;
}

test("change the sign-in email", async ({ page }) => {
  await signIn(page);
  await page.goto("/settings/account");
  const section = page.getByRole("region", { name: /^Sign-in email/ });
  await expect(page.getByTestId("current-email")).toHaveText(EMAIL);
  await section.getByLabel("New email").fill("renamed@example.com");
  await section.getByLabel("Current password").fill("not the password");
  await section.getByRole("button", { name: "Change email" }).click();
  await expect(section.getByRole("alert")).toHaveText("That password is wrong.");
  await section.getByLabel("New email").fill("renamed@example.com");
  await section.getByLabel("Current password").fill(PASSWORD);
  await section.getByRole("button", { name: "Change email" }).click();
  await expect(section.getByRole("status")).toContainText("Email changed");
  await expect(page.getByTestId("current-email")).toHaveText("renamed@example.com");
  // Back to the original, for the other specs.
  const back = await page.request.post("/api/v1/account/email", {
    data: { email: EMAIL, password: PASSWORD },
  });
  expect(back.ok()).toBe(true);
});

test("create an API token, use it, revoke it", async ({ page }) => {
  await signIn(page);
  await page.goto("/settings/devices");
  // This browser is listed with a readable name and the badge.
  const devices = page.getByRole("region", { name: /^Devices/ });
  const current = devices.getByTestId("device-row").filter({ hasText: "this device" });
  await expect(current).toHaveCount(1);
  await expect(current.locator("strong")).toContainText(/^Chrome on /);

  const tokens = page.getByRole("region", { name: /^API tokens/ });
  await tokens.getByLabel("Token name").fill("E2E script");
  await tokens.getByLabel("Current password").fill(PASSWORD);
  await tokens.getByRole("button", { name: "Create token" }).click();
  const secret = tokens.getByTestId("once-secret");
  await expect(secret).toHaveText(/^lmn_/);
  const token = (await secret.textContent()) ?? "";

  const api = await request.newContext({ baseURL: BASE_URL });
  const me = await api.get("/api/v1/auth/session", { headers: { authorization: `Bearer ${token}` } });
  expect(me.status()).toBe(200);
  expect((await me.json()).user.email).toBe(EMAIL);

  await tokens.getByRole("button", { name: "Done" }).click();
  await expect(secret).toBeHidden();
  const row = tokens.getByTestId("device-row").filter({ hasText: "E2E script" });
  await row.getByRole("button", { name: "Revoke" }).click();
  await page.getByRole("dialog", { name: "Are you sure?" }).getByRole("button", { name: "Revoke" }).click();
  await expect(row).toBeHidden();
  const after = await api.get("/api/v1/auth/session", { headers: { authorization: `Bearer ${token}` } });
  expect(after.status()).toBe(401);
  await api.dispose();
});

test("admin resets a user's password and disables them", async ({ page }) => {
  await signIn(page);
  const bob = await otherUser(page, "bob@example.com");
  try {
    await page.goto("/settings/users");
    await expect(page.getByTestId("users-total")).toHaveText("2");
    await page.getByPlaceholder("Search by name or email").fill("bob");
    const row = page.getByTestId("user-row");
    await expect(row).toHaveCount(1);
    await expect(row).toHaveAttribute("data-email", "bob@example.com");
    const confirm = page.getByRole("dialog", { name: "Are you sure?" });

    // A new password, made by the server and shown once.
    await row.getByRole("button", { name: /Actions for/ }).click();
    await page.getByRole("menuitem", { name: "Set a new password" }).click();
    await confirm.getByRole("button", { name: "Set a new password" }).click();
    const secret = page.getByTestId("once-secret");
    await expect(secret).not.toBeEmpty();
    const password = (await secret.textContent()) ?? "";
    expect((await bob.get("/api/v1/auth/session")).status()).toBe(401);
    const relog = await bob.post("/api/v1/auth/login", { data: { email: "bob@example.com", password } });
    expect(relog.status()).toBe(200);
    expect((await bob.get("/api/v1/auth/session")).status()).toBe(200);

    // Disabled: signed out at once, and sign-in is refused.
    await row.getByRole("button", { name: /Actions for/ }).click();
    await page.getByRole("menuitem", { name: "Disable" }).click();
    await confirm.getByRole("button", { name: "Disable" }).click();
    await expect(row.getByText("Disabled")).toBeVisible();
    expect((await bob.get("/api/v1/auth/session")).status()).toBe(401);
    const refused = await bob.post("/api/v1/auth/login", { data: { email: "bob@example.com", password } });
    expect(refused.status()).toBe(401);

    // Delete the account and its library (back to one account).
    await row.getByRole("button", { name: /Actions for/ }).click();
    await page.getByRole("menuitem", { name: "Delete account and library" }).click();
    await confirm.getByRole("button", { name: "Delete account and library" }).click();
    await expect(row).toHaveCount(0);
    await page.getByPlaceholder("Search by name or email").fill("");
    await expect(page.getByTestId("users-total")).toHaveText("1");
  } finally {
    // Whatever happened above, leave a single account behind.
    await removeUser(page, "bob@example.com");
    await bob.dispose();
  }
});

test("export downloads the account's data", async ({ page }) => {
  await signIn(page);
  await page.goto("/settings/account");
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export your data" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toMatch(/^lumen-export-\d{4}-\d{2}-\d{2}\.json$/);
  const data = JSON.parse(await readFile(await file.path(), "utf8"));
  expect(data.format).toBe("lumen-export");
  expect(data.account.email).toBe(EMAIL);
  expect(data.subscriptions_opml).toContain("<opml");
  expect(Array.isArray(data.saved_entries)).toBe(true);
});
