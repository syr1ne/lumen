// What people see instead of a blank page when the app hits an error it
// can't recover from (legacy about.rs:257-288): reload, copy the details for
// a report, or start in safe mode (custom CSS off).

import { createSignal, Show } from "solid-js";
import { locale, t } from "../i18n";
import { crashDetails, diagnostics, NEW_ISSUE } from "../lib/about";

export function CrashScreen(props: { error: unknown }) {
  const details = () =>
    crashDetails(
      props.error,
      diagnostics({ web: __APP_VERSION__, language: locale() }),
      typeof location === "undefined" ? "" : location.pathname + location.search,
    );
  const [copied, setCopied] = createSignal<"yes" | "no">();
  const copy = () =>
    navigator.clipboard.writeText(details()).then(
      () => setCopied("yes"),
      () => setCopied("no"),
    );
  // Logged too, for people who look at the console.
  console.error(props.error);
  return (
    <main class="crash-page" role="alert">
      <div class="crash-card">
        <p class="brand">Lumen</p>
        <h1>{t("crash.title")}</h1>
        <p>{t("crash.body")}</p>
        <div class="cells crash-actions">
          <button type="button" class="cell primary" onClick={() => location.reload()}>
            {t("crash.reload")}
          </button>
          <button type="button" class="cell" onClick={() => void copy()}>
            {copied() === "yes" ? t("crash.copied") : t("crash.copy")}
          </button>
          <a class="cell" href="/?safe">
            {t("crash.safe_mode")}
          </a>
          <a class="cell" href={NEW_ISSUE} target="_blank" rel="noopener noreferrer">
            {t("crash.report")}
          </a>
        </div>
        <Show when={copied() === "no"}>
          <p class="form-error">{t("crash.copy_failed")}</p>
        </Show>
        <details class="crash-details">
          <summary class="label">{t("crash.details")}</summary>
          <pre>{details()}</pre>
        </details>
      </div>
    </main>
  );
}

/**
 * A way to test the crash screen: `?crash` throws while rendering, but only
 * in development or with `lumen.dev` set in this browser's storage (the
 * end-to-end tests set it), so a stray link can't crash anyone's app.
 */
export function CrashProbe() {
  let dev = import.meta.env.DEV;
  try {
    dev ||= localStorage.getItem("lumen.dev") === "1";
  } catch {
    // No storage: not a test browser.
  }
  if (dev && new URLSearchParams(location.search).has("crash")) {
    throw new Error("Crash test (?crash)");
  }
  return null;
}
