// Downloading an OPML export: a plain link in browsers (same origin, with
// the session cookie), the shell's save-to-Downloads in the desktop app.

import { desktop, shellMessage } from "../../api/desktop";
import { isDesktop } from "../../api/transport";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { type ExportOptions, exportHref, exportQuery } from "./exportLink";

export async function downloadOpml(o: ExportOptions): Promise<void> {
  if (isDesktop()) {
    try {
      toast({ title: t("desktop.saved_to", { path: await desktop.exportOpml(exportQuery(o)) }) });
    } catch (e) {
      toast({ title: t("error.invalid", { detail: shellMessage(e) }) });
    }
    return;
  }
  const a = document.createElement("a");
  a.href = exportHref(o);
  a.download = "lumen.opml";
  document.body.append(a);
  a.click();
  a.remove();
}
