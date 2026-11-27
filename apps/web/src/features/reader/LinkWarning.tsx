// "Open a link to another site?" with Open, Always trust {host} and Cancel.
// Loaded the first time a link asks (features/reader/links.ts).

import { Show } from "solid-js";
import { Dialog } from "../../components/Dialog";
import { t } from "../../i18n";
import { setTrustedDomains, trustedDomains } from "../../lib/prefs";
import { hostOf } from "./extras";
import { clearPendingLink, openNow, pendingLink } from "./links";

export default function LinkWarning() {
  const host = () => hostOf(pendingLink()) ?? "";
  const open = (trust: boolean) => {
    const url = pendingLink();
    clearPendingLink();
    if (!url) return;
    if (trust && host() && !trustedDomains().includes(host()))
      setTrustedDomains([...trustedDomains(), host()]);
    openNow(url);
  };
  return (
    <Dialog
      open={!!pendingLink()}
      onClose={clearPendingLink}
      title={t("links.title")}
      class="confirm-dialog link-warning"
    >
      <Show when={pendingLink()}>
        {(url) => (
          <>
            <p class="link-preview">{url()}</p>
            <div class="row">
              <button type="button" class="button" onClick={clearPendingLink}>
                {t("action.cancel")}
              </button>
              <Show when={host()}>
                <button type="button" class="button" onClick={() => open(true)}>
                  {t("links.trust", { host: host() })}
                </button>
              </Show>
              <button type="button" class="button primary" autofocus onClick={() => open(false)}>
                {t("links.open")}
              </button>
            </div>
          </>
        )}
      </Show>
    </Dialog>
  );
}
