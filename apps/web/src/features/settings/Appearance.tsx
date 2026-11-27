import { For, type JSX, Show } from "solid-js";
import { isDesktop } from "../../api/transport";
import { LOCALES, type Locale, locale, setLocale, t } from "../../i18n";
import {
  type Layout,
  layout,
  markReadOnOpen,
  proxyImages,
  type Side,
  setLayout,
  setMarkReadOnOpen,
  setProxyImages,
  setSidebarSide,
  setTheme,
  sidebarSide,
  type Theme,
  theme,
} from "../../lib/prefs";

function Choice<T extends string>(props: {
  legend: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
}): JSX.Element {
  return (
    <fieldset class="choices">
      <legend>{props.legend}</legend>
      <For each={props.options}>
        {(o) => (
          <label class="choice">
            <input
              type="radio"
              name={props.legend}
              checked={props.value === o.value}
              onChange={() => props.onChange(o.value)}
            />
            <span>{o.label}</span>
          </label>
        )}
      </For>
    </fieldset>
  );
}

export function Appearance() {
  return (
    <section class="settings-section stack">
      <h2>{t("settings.appearance")}</h2>
      <label>
        {t("settings.language")}
        <select value={locale()} onChange={(e) => setLocale(e.currentTarget.value as Locale)}>
          <For each={LOCALES}>{(l) => <option value={l.id}>{l.name}</option>}</For>
        </select>
      </label>
      <Choice<Theme>
        legend={t("settings.theme")}
        value={theme()}
        onChange={setTheme}
        options={[
          { value: "system", label: t("settings.theme_system") },
          { value: "light", label: t("settings.theme_light") },
          { value: "dark", label: t("settings.theme_dark") },
        ]}
      />
      <Choice<Layout>
        legend={t("settings.layout")}
        value={layout()}
        onChange={setLayout}
        options={[
          { value: "auto", label: t("settings.layout_auto") },
          { value: "three", label: t("settings.layout_three") },
          { value: "wide", label: t("settings.layout_wide") },
        ]}
      />
      <Choice<Side>
        legend={t("settings.sidebar_side")}
        value={sidebarSide()}
        onChange={setSidebarSide}
        options={[
          { value: "left", label: t("settings.side_left") },
          { value: "right", label: t("settings.side_right") },
        ]}
      />
      <label class="check">
        <input
          type="checkbox"
          checked={markReadOnOpen()}
          onChange={(e) => setMarkReadOnOpen(e.currentTarget.checked)}
        />
        {t("settings.mark_read_on_open")}
      </label>
      <Show when={!isDesktop()}>
        <label class="check">
          <input
            type="checkbox"
            checked={proxyImages()}
            onChange={(e) => setProxyImages(e.currentTarget.checked)}
          />
          {t("settings.proxy_images")}
        </label>
      </Show>
    </section>
  );
}
