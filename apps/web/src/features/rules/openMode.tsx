// How the reader opens an entry when one of your rules asks ("fetch the
// full article" opens it in full text; "open the website instead" offers
// the page itself). Once per entry per session, so switching back sticks.
// The page isn't framed in the reader: most sites refuse to be, and the
// CSP allows only video players; it opens in the browser instead.

import { Show } from "solid-js";
import type { Entry } from "../../api/client";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";

const applied = new Set<number>();

/** The rule's open mode for this entry, the first time it is opened. */
export function takeOpenMode(entry: Pick<Entry, "id" | "open_mode">): Entry["open_mode"] {
  if (!entry.open_mode || applied.has(entry.id)) return undefined;
  applied.add(entry.id);
  return entry.open_mode;
}

/** For tests: forget which entries were opened. */
export function resetOpenModes(): void {
  applied.clear();
}

/** "A rule opens this on its website", with the link and "read here". */
export function WebsiteNotice(props: { url: string | null | undefined; onDismiss: () => void }) {
  return (
    <Show when={safeUrl(props.url)}>
      {(url) => (
        <div class="website-notice" role="note">
          <p>{t("reader.website_rule")}</p>
          <div class="cells">
            <a class="cell primary" href={url()} target="_blank" rel="noopener noreferrer">
              <Icon name="external" size={16} /> {t("reader.open_website")}
            </a>
            <button type="button" class="cell" onClick={() => props.onDismiss()}>
              {t("reader.read_here")}
            </button>
          </div>
        </div>
      )}
    </Show>
  );
}
