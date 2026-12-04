// Saving a file the page made (an export, a quote card). Browsers download
// it through a temporary link; the desktop app can't, so the shell writes it
// to Downloads (never over an existing file) and we say where.

import { ApiError } from "../api/client";
import { desktop, shellMessage } from "../api/desktop";
import { isDesktop } from "../api/transport";
import { toast } from "../components/Toasts";
import { t } from "../i18n";

/** Saves `blob` as `name`. Rejects if the desktop app couldn't save it. */
export async function saveBlob(blob: Blob, name: string): Promise<void> {
  if (isDesktop()) {
    let path: string;
    try {
      path = await desktop.saveExport(blob, name);
    } catch (e) {
      throw new Error(t("error.invalid", { detail: shellMessage(e) }));
    }
    toast({ title: t("desktop.saved_to", { path }) });
    return;
  }
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

/**
 * Saves a picture's original to Downloads in the desktop app (browsers
 * follow the Download link instead) and says where, or why it couldn't.
 */
export async function saveImage(url: string): Promise<void> {
  try {
    const path = await desktop.saveImage(url);
    toast({ title: t("desktop.saved_to", { path }) });
  } catch (e) {
    toast({ title: t("error.invalid", { detail: shellMessage(e) }) });
  }
}

/** The server's refusal as the shell passes it on. */
function isServerRefusal(e: unknown): e is { status: number; error: string; message?: string } {
  const r = e as { status?: unknown; error?: unknown } | null;
  return typeof r === "object" && r !== null && typeof r.status === "number" && typeof r.error === "string";
}

/**
 * "Download your data" in the desktop app: the shell streams the export
 * straight to Downloads (it can be larger than any answer the page gets)
 * and we say where. Rejects with the server's error (too many exports this
 * hour, hidden feeds locked) as an `ApiError`, or the shell's reason.
 */
export async function saveAccountExport(includeHidden: boolean): Promise<void> {
  let path: string;
  try {
    path = await desktop.exportData(includeHidden);
  } catch (e) {
    if (isServerRefusal(e)) throw new ApiError(e.status, e.error, e.message ?? "");
    throw new Error(t("error.invalid", { detail: shellMessage(e) }));
  }
  toast({ title: t("desktop.saved_to", { path }) });
}
