import { expect, test, type APIRequestContext } from "@playwright/test";
import { FIX, entries, ready, seed, subscribe } from "./helpers";

/** Point Lumen at the fixture server's fake AI provider. */
async function setupAi(request: APIRequestContext, extra: Record<string, unknown> = {}) {
  const p = await (
    await request.post("/api/ai/providers", {
      data: { kind: "compatible", name: "Fixture AI", base_url: `${FIX}/llm/v1` },
    })
  ).json();
  const s = await (await request.get("/api/settings/ai")).json();
  s.models.chat = { provider_id: p.id, model: "fixture-chat" };
  Object.assign(s, extra);
  const res = await request.put("/api/settings/ai", { data: s });
  expect(res.ok(), await res.text()).toBeTruthy();
  return p.id as number;
}

/** Remove providers (which also clears the models) and restore defaults. */
async function teardownAi(request: APIRequestContext) {
  for (const p of await (await request.get("/api/ai/providers")).json()) {
    await request.delete(`/api/ai/providers/${p.id}`);
  }
  const s = await (await request.get("/api/settings/ai")).json();
  Object.assign(s, { output_language: "", auto_summary: false, auto_translate: false, semantic_index: false });
  await request.put("/api/settings/ai", { data: s });
  for (const t of await (await request.get("/api/ai/tasks")).json()) {
    await request.delete(`/api/ai/tasks/${t.id}`);
  }
}

test.afterEach(async ({ request }) => teardownAi(request));

test("AI settings: add a provider, then summarize and translate an entry", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}&n=3`);
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+,");
  await page.locator(".settings-tab", { hasText: "AI" }).click();
  await page.locator(".settings-section").filter({ has: page.locator("h3", { hasText: "Providers" }) }).getByRole("button", { name: "+ Add" }).click();
  const form = page.locator(".channel-form", { hasText: "API address" });
  await form.locator("select").first().selectOption("compatible");
  await form.locator("label", { hasText: "Name" }).locator("input").fill("Fixture AI");
  await form.locator("label", { hasText: "API address" }).locator("input").fill(`${FIX}/llm/v1`);
  await form.getByRole("button", { name: "Save and test" }).click();
  await expect(page.locator(".toast", { hasText: "Connected; 2 models available" })).toBeVisible();
  // The first provider becomes the chat provider; pick a model from the list it reported.
  const chat = page.locator(".model-picker", { hasText: "Chat, shortcuts and tasks" });
  await expect(chat.locator("select")).toHaveValue(/\d+/);
  await chat.locator("input").fill("fixture-chat");
  await chat.locator("input").press("Tab");
  await expect.poll(async () => (await (await request.get("/api/settings/ai")).json()).models.chat.model).toBe("fixture-chat");
  await page.keyboard.press("Escape");

  await page.locator(".entry-row", { hasText: `${s} article 1` }).click();
  await page.getByRole("button", { name: "Summarize with AI" }).click();
  await expect(page.locator(".ai-summary")).toContainText("Fixture summary: the entry is about testing.");
  await expect(page.locator(".ai-summary-foot")).toContainText("fixture-chat");

  // Translate into Japanese (the fixture marks translations with [TR]).
  const st = await (await request.get("/api/settings/ai")).json();
  st.output_language = "ja";
  await request.put("/api/settings/ai", { data: st });
  await page.reload();
  await ready(page);
  await page.keyboard.press("Shift+T");
  await expect(page.locator(".article-title .title-tr")).toHaveText(`[TR] ${s} article 1`);
  await expect(page.locator(".prose .ai-tr").first()).toContainText(`[TR] Body of ${s} article 1`);
  // Translation only.
  st.translation_mode = "translation_only";
  await request.put("/api/settings/ai", { data: st });
  await page.reload();
  await ready(page);
  await expect(page.locator(".article-title.translated-only")).toBeVisible();
  await expect(page.locator(".reader-scroll .prose").first()).toContainText(`[TR] Body of ${s} article 1`);
  await expect(page.locator(".reader-scroll .prose .ai-tr")).toHaveCount(0);
  st.translation_mode = "bilingual";
  await request.put("/api/settings/ai", { data: st });
});

test("AI chat: tools, streaming answer, history and entry links", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}&n=2`);
  await setupAi(request);
  await page.goto("/");
  await ready(page);
  await page.keyboard.press("ControlOrMeta+i");
  const chat = page.locator(".chat");
  await expect(chat).toBeVisible();
  await expect(chat.locator(".chat-starters")).toBeVisible();
  await page.locator("#chat-input").fill(`Please search for quokka${s}`);
  await page.locator("#chat-input").press("Enter");
  await expect(chat.locator(".msg.user")).toContainText(`quokka${s}`);
  await expect(chat.locator(".tool-call summary")).toContainText("Searched your entries");
  await expect(chat.locator(".msg.assistant .msg-body")).toContainText("Here is what I found");
  await expect(chat.locator(".msg-foot")).toContainText("fixture-chat");
  // An automatic title, and the session in the history.
  await expect(chat.locator(".chat-title")).toHaveText("Fixture chat");
  await chat.getByRole("button", { name: "Chat history" }).click();
  await expect(chat.locator(".chat-session", { hasText: "Fixture chat" })).toBeVisible();
  await chat.locator(".chat-session-open", { hasText: "Fixture chat" }).click();
  await expect(chat.locator(".msg.assistant")).toHaveCount(1);
  // Context chips and /-shortcuts.
  await page.locator(".entry-row", { hasText: `${s} article 1` }).click();
  await expect(page.locator(".article-title")).toContainText(`${s} article 1`);
  await expect(chat.locator(".composer-chips .chip", { hasText: `${s} article 1` })).toBeVisible();
  await page.locator("#chat-input").fill("/key");
  await expect(chat.locator(".typeahead li", { hasText: "Key points" })).toBeVisible();
  await page.locator("#chat-input").press("Enter");
  await expect(page.locator("#chat-input")).toHaveValue(/key points/i);
  // Full page and close.
  await chat.getByRole("button", { name: "Toggle full page" }).click();
  await expect(page.locator(".chat.full")).toBeVisible();
  await chat.getByRole("button", { name: "Close chat" }).click();
  await expect(page.locator(".chat")).toHaveCount(0);
  await expect(page.locator(".ai-launcher")).toBeVisible();
});

test("AI: sort the timeline by relevance and run a scheduled task", async ({ page, request }) => {
  const s = seed();
  const feed = await subscribe(request, `/articles.xml?seed=${s}&n=4`);
  await setupAi(request);
  await page.goto(`/articles/feed/${feed.id}`);
  await ready(page);
  const titles = page.locator(".entry-row .entry-title");
  await expect(titles.first()).toContainText(`${s} article 1`);
  await page.getByRole("button", { name: "Sort by AI relevance" }).click();
  await expect(titles.first()).toContainText(`${s} article 4`);
  await expect(page.getByRole("button", { name: "Sort by AI relevance" })).toHaveAttribute("aria-pressed", "true");

  await page.keyboard.press("ControlOrMeta+,");
  await page.locator(".settings-tab", { hasText: "AI" }).click();
  const section = page.locator(".settings-section").filter({ has: page.locator("h3", { hasText: "Scheduled tasks" }) });
  await section.getByRole("button", { name: "+ Add" }).click();
  const form = page.locator(".channel-form", { hasText: "Repeat" });
  await form.locator("label", { hasText: "Name" }).locator("input").fill(`${s} digest`);
  await form.locator("textarea").fill("Summarise yesterday.");
  await form.getByRole("button", { name: "Mondays 9:00" }).click();
  await form.getByRole("button", { name: "Save task" }).click();
  const row = section.locator(".channel", { hasText: `${s} digest` });
  await expect(row).toContainText("Every Monday at 09:00");
  await row.getByRole("button", { name: "Run now" }).click();
  // The report opens in the chat.
  await expect(page.locator(".chat .msg.assistant .msg-body")).toContainText("You said");
  await expect(page.locator(".chat-title")).toHaveText(`${s} digest`);
  expect((await entries(request, `feed_id=${feed.id}`)).length).toBe(4);
});

test("highlights: mark a passage, add a note, keep it after reload", async ({ page, request }) => {
  const s = seed();
  await subscribe(request, `/articles.xml?seed=${s}&n=1`);
  await page.goto("/");
  await ready(page);
  await page.locator(".entry-row", { hasText: `${s} article 1` }).click();
  const prose = page.locator(".reader-scroll .prose").first();
  await expect(prose).toContainText("It mentions the word");
  // Select "mentions the word" in the first paragraph, as a user would.
  await prose.evaluate((root) => {
    const p = root.querySelector("p")!;
    const t = p.firstChild as Text;
    const i = t.data.indexOf("mentions the word");
    const r = document.createRange();
    r.setStart(t, i);
    r.setEnd(t, i + "mentions the word".length);
    const sel = window.getSelection()!;
    sel.removeAllRanges();
    sel.addRange(r);
    p.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
  });
  await page.locator(".selection-bar").getByRole("button", { name: "Highlight" }).click();
  await expect(prose.locator("mark.hl")).toHaveText("mentions the word");
  const item = page.locator(".highlights .hl-item");
  await expect(item).toContainText("mentions the word");
  await item.locator("textarea").fill("Remember this");
  await item.locator("textarea").blur();
  await item.getByRole("button", { name: "green highlight" }).click();
  await expect(page.locator(".highlights .hl-item.hl-green")).toBeVisible();
  await page.reload();
  await ready(page);
  await expect(page.locator(".reader-scroll .prose mark.hl.hl-green")).toHaveText("mentions the word");
  await expect(page.locator(".highlights textarea")).toHaveValue("Remember this");
  await page.locator(".highlights").getByRole("button", { name: "Delete highlight" }).click();
  await expect(page.locator(".reader-scroll .prose mark.hl")).toHaveCount(0);
});

test("episodes without a transcript can be transcribed", async ({ page, request }) => {
  const s = seed();
  const pid = await setupAi(request);
  const st = await (await request.get("/api/settings/ai")).json();
  st.models.transcription = { provider_id: pid, model: "fixture-stt" };
  await request.put("/api/settings/ai", { data: st });
  await subscribe(request, `/podcast.xml?seed=${s}&transcript=0`, { view: "audio" });
  await page.goto("/audio");
  await ready(page);
  await page.locator(".entry-row", { hasText: `${s} episode 1` }).click();
  await page.getByRole("button", { name: "Transcribe with AI" }).click();
  await expect(page.getByRole("tab", { name: "Transcript" })).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".transcript")).toContainText("A transcript made by the fixture.");
});
