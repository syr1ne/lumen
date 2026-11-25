import { expect, test } from "@playwright/test";
import { FIX, ready, seed, subscribe, treeRow } from "./helpers";

test("custom integration: set it up, preview it, save an entry with it", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}&n=1`);
  await page.goto("/");
  await ready(page);
  await treeRow(page, `${s} Articles`).click();
  await page.locator(".entry-row").first().click();
  await expect(page.locator(".article-title")).toHaveText(`${s} article 1`);

  await page.keyboard.press("ControlOrMeta+,");
  await page.locator(".settings-tab", { hasText: "Integrations" }).click();
  await page.locator(".settings-section", { hasText: "Custom integrations" }).getByRole("button", { name: "+ Add" }).click();
  const form = page.locator(".custom-form");
  await form.locator("label", { hasText: "Name" }).locator("input").fill(`${s} hook`);
  await form.locator("label.stacked-field", { hasText: "URL" }).locator("input").fill(`${FIX}/hook/${s}?u=[url]`);
  await form.getByRole("button", { name: "Preview with the open entry" }).click();
  await expect(form.locator("pre.example")).toContainText(`"title": "${s} article 1"`);
  await form.getByRole("button", { name: "Save" }).click();
  await expect(page.locator(".channel", { hasText: `${s} hook` })).toBeVisible();
  await page.keyboard.press("Escape");

  // Save the open entry through the "Save to…" menu (Shift+S).
  await page.locator(".reader").click();
  await page.keyboard.press("Shift+S");
  await page.getByRole("menuitem", { name: `${s} hook` }).click();
  await expect(page.locator(".toast", { hasText: `Sent to ${s} hook` })).toBeVisible();
  const got = await (await request.get(`${FIX}/hook/${s}`)).json();
  expect(JSON.parse(got.body)).toMatchObject({ title: `${s} article 1` });

  // Clean up.
  const custom = await (await request.get("/api/integrations/custom")).json();
  for (const c of custom) await request.delete(`/api/integrations/custom/${c.id}`);
});
