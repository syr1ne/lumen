// Copying and sharing links from the media views.

import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";

/** Copies `text`, saying so once the clipboard took it. */
export async function copyLink(text: string, done = t("media.link_copied")): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast({ title: done });
  } catch (err) {
    toastError(err);
  }
}

/** The system share sheet where there is one; otherwise copies the link. */
export async function shareLink(url: string, title?: string): Promise<void> {
  if (typeof navigator.share === "function") {
    try {
      await navigator.share(title ? { url, title } : { url });
    } catch (err) {
      // Closing the share sheet isn't an error.
      if ((err as { name?: string }).name !== "AbortError") toastError(err);
    }
    return;
  }
  await copyLink(url, t("media.link_copied_no_share"));
}
