import { expect, test as setup } from "@playwright/test";

import { ADMIN } from "./helpers";

/**
 * Create the first account (or sign in when a reused server already has it)
 * and save the session cookie for every other test.
 */
setup("sign in", async ({ request }) => {
  const status = await (await request.get("/api/auth/status")).json();
  const res = status.setup_needed
    ? await request.post("/api/auth/setup", { data: ADMIN })
    : await request.post("/api/auth/login", { data: { email: ADMIN.email, password: ADMIN.password } });
  expect(res.ok(), await res.text()).toBeTruthy();
  // Skip the welcome tour: the tests start from an empty library.
  const ui = await (await request.get("/api/settings/ui")).json();
  const saved = await request.put("/api/settings/ui", { data: { ...ui, onboarded: true } });
  expect(saved.ok(), await saved.text()).toBeTruthy();
  await request.storageState({ path: ".auth/state.json" });
});
