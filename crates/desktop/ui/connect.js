// First-run choice between local and remote mode (ADR 0010).
const invoke = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args);
const $ = (id) => document.getElementById(id);

function mode() {
  return document.querySelector("input[name=mode]:checked").value;
}

function sync() {
  $("url-field").hidden = mode() !== "remote";
  if (mode() === "remote") $("url").focus();
}

document.addEventListener("DOMContentLoaded", async () => {
  document.querySelectorAll("input[name=mode]").forEach((r) => r.addEventListener("change", sync));
  try {
    const info = await invoke("desktop_info");
    if (info.server_url) $("url").value = info.server_url;
    if (info.mode === "remote") document.querySelector("input[value=remote]").checked = true;
    // Phones connect to a server; there's no built-in one (ADR 0011).
    if (info.platform && info.platform !== "desktop") {
      document.querySelector("input[value=remote]").checked = true;
      $("local-choice").hidden = true;
      document.querySelector(".choices").hidden = true;
      $("title").textContent = "Connect to your Lumen server";
      $("note").textContent = "You can switch servers later in Settings › General.";
    }
  } catch (_) {}
  sync();
  $("form").addEventListener("submit", async (ev) => {
    ev.preventDefault();
    $("error").hidden = true;
    $("go").disabled = true;
    $("go").textContent = mode() === "remote" ? "Connecting…" : "Starting…";
    try {
      await invoke("choose_mode", { mode: mode(), url: mode() === "remote" ? $("url").value : null });
    } catch (e) {
      $("error").textContent = String(e);
      $("error").hidden = false;
      $("go").disabled = false;
      $("go").textContent = "Continue";
    }
  });
});
