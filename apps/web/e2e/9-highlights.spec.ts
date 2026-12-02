import { expect, type Page, test } from "@playwright/test";
import { FEED_PORT } from "./global-setup";

// Highlights and notes (batch B10): highlight a selection with a note, find
// it again after a reload, and jump back to it from the Highlights view.
// Runs after 1-reader.spec.ts (which creates the account); works on its own too.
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

/** Follows the docs feed (once), opens its guide and returns the reader. */
async function openGuide(page: Page) {
  const url = `${BASE}/docs.xml`;
  const res = await page.request.post("/api/v1/subscriptions", { data: { url, view_type: 0 } });
  expect([201, 409]).toContain(res.status());
  let feedId = 0;
  await expect(async () => {
    const lib = await (await page.request.get("/api/v1/library")).json();
    const sub = lib.subscriptions.find((s: { url: string }) => s.url === url);
    expect(sub?.last_success_at).toBeTruthy();
    feedId = sub.feed_id;
  }).toPass({ timeout: 20_000 });
  await page.goto(`/feed/${feedId}`);
  await page.getByRole("region", { name: "Entries" }).getByText("A guide with code", { exact: true }).click();
  const reader = page.getByRole("region", { name: "Reader" });
  await expect(reader.getByRole("heading", { name: "A guide with code" })).toBeVisible();
  return reader;
}

/** Selects `text` inside the article's paragraph that starts with `para`. */
async function selectText(page: Page, para: string, text: string) {
  await page.evaluate(
    ([para, text]) => {
      const p = [...document.querySelectorAll(".reader .article-body p")].find((el) =>
        el.textContent?.startsWith(para as string),
      );
      const node = p?.firstChild;
      if (!(node instanceof Text)) throw new Error("no paragraph");
      const at = node.data.indexOf(text as string);
      const range = document.createRange();
      range.setStart(node, at);
      range.setEnd(node, at + (text as string).length);
      const sel = document.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
    },
    [para, text],
  );
}

test.beforeEach(async ({ page }) => {
  await signIn(page);
  // A clean slate: earlier runs' highlights go.
  const page1 = await (await page.request.get("/api/v1/highlights?limit=500")).json();
  for (const h of page1.items) await page.request.delete(`/api/v1/highlights/${h.id}`);
});

test("highlight a passage with a note; it is still there after a reload", async ({ page }) => {
  const reader = await openGuide(page);
  await selectText(page, "Intro with", "a needle in it");
  const bar = reader.getByRole("toolbar", { name: "Selected text" });
  await bar.getByRole("button", { name: "Note" }).click();
  const editor = reader.getByRole("dialog", { name: "Highlight" });
  await expect(editor).toBeVisible();
  const note = editor.getByRole("textbox", { name: "Note" });
  await expect(note).toBeFocused();
  await note.fill("Remember the needle");
  const saved = page.waitForResponse(
    (r) => r.request().method() === "PATCH" && r.url().includes("/highlights/"),
  );
  await editor.getByRole("button", { name: "Done" }).click();
  await saved;
  await expect(editor).toBeHidden();
  await expect(reader.locator("mark.hl")).toHaveText("a needle in it");

  await page.reload();
  await expect(reader.getByRole("heading", { name: "A guide with code" })).toBeVisible();
  await expect(reader.locator("mark.hl")).toHaveText("a needle in it");
  const panel = reader.getByRole("region", { name: /Highlights/ });
  await expect(panel.getByRole("button", { name: "a needle in it" })).toBeVisible();
  await expect(panel.getByRole("textbox", { name: /Note on/ })).toHaveValue("Remember the needle");

  // Clicking the mark opens its editor: another colour, then delete and undo.
  await reader.locator("mark.hl").click();
  await editor.getByRole("button", { name: "Blue" }).click();
  await expect(reader.locator("mark.hl")).toHaveAttribute("data-color", "blue");
  await editor.getByRole("button", { name: "Delete highlight" }).click();
  await expect(reader.locator("mark.hl")).toHaveCount(0);
  await page.getByRole("button", { name: /Highlight deleted/ }).click();
  await expect(reader.locator("mark.hl")).toHaveText("a needle in it");
  await expect(reader.locator("mark.hl")).toHaveAttribute("data-color", "blue");
});

test("the Highlights view lists it and jumps back to the passage", async ({ page }) => {
  const reader = await openGuide(page);
  // Far down the article, so the jump has to scroll.
  await selectText(page, "Another needle", "Another needle here");
  await page.keyboard.press("Shift+H");
  await expect(reader.locator("mark.hl")).toHaveText("Another needle here");

  await page.getByRole("navigation", { name: "Library" }).getByRole("link", { name: "Highlights" }).click();
  await expect(page).toHaveURL(/\/highlights/);
  const pane = page.getByRole("region", { name: "Highlights", exact: true });
  const row = pane.getByRole("button", { name: /Another needle here/ });
  await expect(row).toBeVisible();
  await expect(row).toContainText("A guide with code");
  // Search narrows the list.
  await pane.getByRole("searchbox", { name: "Search highlights and notes" }).fill("nothing like this");
  await expect(pane.getByText("No highlights match.")).toBeVisible();
  await pane.getByRole("searchbox", { name: "Search highlights and notes" }).fill("needle");
  await row.click();
  await expect(reader.getByRole("heading", { name: "A guide with code" })).toBeVisible();
  await expect(reader.locator("mark.hl")).toBeInViewport();
});
