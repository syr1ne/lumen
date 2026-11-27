// Settings → Appearance → Articles: code colours, the feed's own styles,
// the auto-hiding toolbar, and asking before links leave for other sites
// (with the sites that never ask).

import { createSignal, For, Show } from "solid-js";
import { FormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import {
  autoHideToolbar,
  codeHighlight,
  inlineStyles,
  linkWarning,
  setAutoHideToolbar,
  setCodeHighlight,
  setInlineStyles,
  setLinkWarning,
  setTrustedDomains,
  trustedDomains,
} from "../../lib/prefs";
import { SwitchRow } from "../settings/controls";
import { cleanDomain } from "./extras";

function TrustedDomains() {
  const [draft, setDraft] = createSignal("");
  const [error, setError] = createSignal<string>();
  const add = (e: SubmitEvent) => {
    e.preventDefault();
    const domain = cleanDomain(draft());
    if (!domain) {
      setError(t("links.domain_invalid"));
      return;
    }
    setError(undefined);
    if (!trustedDomains().includes(domain)) setTrustedDomains([...trustedDomains(), domain].sort());
    setDraft("");
  };
  return (
    <div class="setting trusted-domains">
      <div class="setting-head">
        <span class="label">{t("links.trusted")}</span>
      </div>
      <p class="setting-hint">{t("links.trusted_hint")}</p>
      <ul class="trusted-list">
        <For
          each={trustedDomains()}
          fallback={<li class="muted trusted-empty">{t("links.trusted_none")}</li>}
        >
          {(d) => (
            <li class="cells">
              <span class="trusted-name">{d}</span>
              <button
                type="button"
                class="icon-button"
                aria-label={t("links.untrust", { host: d })}
                title={t("links.untrust", { host: d })}
                onClick={() => setTrustedDomains(trustedDomains().filter((x) => x !== d))}
              >
                <Icon name="x" size={16} />
              </button>
            </li>
          )}
        </For>
      </ul>
      <form class="cells trusted-add" onSubmit={add}>
        <input
          type="text"
          value={draft()}
          placeholder="example.com"
          aria-label={t("links.add_domain")}
          spellcheck={false}
          autocapitalize="off"
          onInput={(e) => setDraft(e.currentTarget.value)}
        />
        <button type="submit" class="cell">
          {t("links.add")}
        </button>
      </form>
      <Show when={error()}>
        <FormStatus error={error()} />
      </Show>
    </div>
  );
}

export default function ReaderSettings() {
  return (
    <section class="settings-section" aria-labelledby="articles-h">
      <h2 id="articles-h">{t("appearance.articles")}</h2>
      <SwitchRow
        label={t("appearance.code_colours")}
        hint={t("appearance.code_colours_hint")}
        checked={codeHighlight()}
        onChange={setCodeHighlight}
      />
      <SwitchRow
        label={t("appearance.inline_styles")}
        hint={t("appearance.inline_styles_hint")}
        checked={inlineStyles()}
        onChange={setInlineStyles}
      />
      <SwitchRow
        label={t("appearance.auto_hide_toolbar")}
        checked={autoHideToolbar()}
        onChange={setAutoHideToolbar}
      />
      <SwitchRow
        label={t("links.warning")}
        hint={t("links.warning_hint")}
        checked={linkWarning()}
        onChange={setLinkWarning}
      />
      <Show when={linkWarning() || trustedDomains().length > 0}>
        <TrustedDomains />
      </Show>
    </section>
  );
}
