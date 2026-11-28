// Settings → Appearance: how Lumen looks and reads. Everything here syncs to
// the account except what is marked "this device only"; every change
// applies at once.

import { createUniqueId, For, lazy, Match, Show, Switch } from "solid-js";
import { isDesktop } from "../../api/transport";
import { confirmAction } from "../../components/Confirm";
import { Icon } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { type Key, LOCALES, locale, setLocale, t } from "../../i18n";
import {
  ACCENTS,
  accentShades,
  cleanFontName,
  DEFAULT_ACCENT,
  FONT_STACKS,
  safeMode,
  setSafeMode,
} from "../../lib/appearance";
import {
  accent,
  CUSTOM_CSS_MAX,
  customCss,
  type DateFormat,
  dateFormat,
  dimDialogs,
  dimRead,
  isPhone,
  type Layout,
  LINE_HEIGHTS,
  layout,
  markReadOnOpen,
  pixelDissolve,
  pointerCursor,
  proxyImages,
  READER_SIZE,
  READING_PREFS,
  type ReaderColor,
  type ReaderWidth,
  readerColor,
  readerFont,
  readerLineHeight,
  readerSize,
  readerWidth,
  reduceMotion,
  resetPrefs,
  type Side,
  setAccent,
  setCustomCss,
  setDateFormat,
  setDimDialogs,
  setDimRead,
  setLayout,
  setMarkReadOnOpen,
  setPixelDissolve,
  setPointerCursor,
  setProxyImages,
  setReaderColor,
  setReaderFont,
  setReaderLineHeight,
  setReaderSize,
  setReaderWidth,
  setReduceMotion,
  setShowThumbnails,
  setSidebarSide,
  setTheme,
  setThumbShape,
  setThumbsViaServer,
  setUiFont,
  setUiScale,
  showThumbnails,
  sidebarSide,
  type Theme,
  type ThumbShape,
  theme,
  thumbShape,
  thumbsViaServer,
  UI_SCALES,
  uiFont,
  uiScale,
} from "../../lib/prefs";
import { syncError, syncStatus } from "../../lib/prefsync";
import { clearDevice } from "../../lib/storage";
import { TimelineSettings } from "../timeline/TimelineSettings";
import { CategoryTabSettings, ReaderToolbarSettings } from "./CellSettings";
import { Choice, RadioCell, Setting, SwitchRow } from "./controls";
import { SpotlightSettings } from "./SpotlightSettings";

// Audio and video settings (features/media), loaded with the page.
const PlaybackSettings = lazy(() => import("../media/PlaybackSettings"));
const ReaderSettings = lazy(() => import("../reader/ReaderSettings"));

const FONT_KINDS = ["", "sans", "serif", "mono"] as const;
type FontKind = (typeof FONT_KINDS)[number] | "custom";

/** Whether preferences reached the account, beside the first heading. */
function SyncState() {
  return (
    <span class="sync-state" role="status">
      <Switch fallback={t("appearance.synced")}>
        <Match when={syncStatus() === "syncing"}>{t("appearance.syncing")}</Match>
        <Match when={syncStatus() === "offline"}>{t("appearance.sync_offline")}</Match>
        <Match when={syncStatus() === "error"}>
          {t("appearance.sync_error", { detail: syncError() ?? "" })}
        </Match>
      </Switch>
    </span>
  );
}

/** A font preference: the default, a kind, or any installed font by name. */
function FontSetting(props: {
  label: string;
  defaultLabel: string;
  placeholder: string;
  value: string;
  onChange: (v: string) => void;
  customDefault: string;
}) {
  const kind = (): FontKind =>
    (FONT_KINDS as readonly string[]).includes(props.value) ? (props.value as FontKind) : "custom";
  return (
    <>
      <Choice<FontKind>
        label={props.label}
        value={kind()}
        class="fonts"
        onChange={(k) => props.onChange(k === "custom" ? props.customDefault : k)}
        options={[
          { value: "", label: props.defaultLabel },
          { value: "sans", label: t("appearance.font_sans"), font: FONT_STACKS.sans },
          { value: "serif", label: t("appearance.font_serif"), font: FONT_STACKS.serif },
          { value: "mono", label: t("appearance.font_mono"), font: FONT_STACKS.mono },
          { value: "custom", label: t("appearance.font_custom") },
        ]}
      />
      <Show when={kind() === "custom"}>
        <label class="setting-field">
          <span class="visually-hidden">{t("appearance.font_name")}</span>
          <input
            type="text"
            value={props.value}
            placeholder={props.placeholder}
            aria-label={t("appearance.font_name")}
            onChange={(e) => {
              const name = cleanFontName(e.currentTarget.value);
              e.currentTarget.value = name;
              if (name) props.onChange(name);
            }}
          />
        </label>
      </Show>
    </>
  );
}

function AccentSetting() {
  const name = createUniqueId();
  const custom = () => (accent().startsWith("#") ? accent() : DEFAULT_ACCENT.light);
  return (
    <Setting label={t("appearance.accent")}>
      <fieldset class="swatch-cells">
        <legend class="visually-hidden">{t("appearance.accent")}</legend>
        <RadioCell
          name={name}
          class="swatch"
          checked={accent() === ""}
          label={t("appearance.accent_default")}
          style={{ "--swatch": DEFAULT_ACCENT.light }}
          onSelect={() => setAccent("")}
        >
          <span class="swatch-fill" />
        </RadioCell>
        <For each={ACCENTS}>
          {(a) => (
            <RadioCell
              name={name}
              class="swatch"
              checked={accent() === a.id}
              label={t(`appearance.accent_${a.id}` as Key)}
              style={{ "--swatch": a.light }}
              onSelect={() => setAccent(a.id)}
            >
              <span class="swatch-fill" />
            </RadioCell>
          )}
        </For>
        <label
          class="swatch swatch-custom"
          data-checked={accent().startsWith("#") ? "" : undefined}
          title={t("appearance.accent_custom")}
          style={{ "--swatch": accentShades(accent())?.light ?? "transparent" }}
        >
          <Show when={accent().startsWith("#")} fallback={<Icon name="plus" size={16} />}>
            <span class="swatch-fill" />
          </Show>
          <input
            type="color"
            aria-label={t("appearance.accent_custom")}
            value={custom()}
            onChange={(e) => setAccent(e.currentTarget.value.toLowerCase())}
          />
        </label>
      </fieldset>
    </Setting>
  );
}

function ReaderSizeSetting() {
  return (
    <Setting label={t("appearance.text_size")}>
      <div class="range-row">
        <input
          type="range"
          min={READER_SIZE.min}
          max={READER_SIZE.max}
          step="1"
          value={readerSize()}
          aria-label={t("appearance.text_size")}
          onInput={(e) => setReaderSize(Number(e.currentTarget.value))}
        />
        <span class="value">{t("appearance.px", { n: readerSize() })}</span>
      </div>
    </Setting>
  );
}

function CustomCssSettings() {
  return (
    <section class="settings-section" aria-labelledby="custom-css-h">
      <h2 id="custom-css-h">
        {t("appearance.custom_css")}
        <span class="sync-state">{t("appearance.device_only")}</span>
      </h2>
      <p class="setting-hint custom-css-hint">{t("appearance.custom_css_hint")}</p>
      <Show when={safeMode()}>
        <p class="setting-hint" role="status">
          {t("appearance.safe_mode")}
        </p>
      </Show>
      <textarea
        class="css-editor"
        spellcheck={false}
        maxLength={CUSTOM_CSS_MAX}
        aria-label={t("appearance.custom_css")}
        value={customCss()}
        onInput={(e) => setCustomCss(e.currentTarget.value)}
      />
      <div class="section-actions">
        <button type="button" class="cell" disabled={!customCss()} onClick={() => setCustomCss("")}>
          {t("appearance.custom_css_clear")}
        </button>
        <Show when={safeMode()}>
          <button type="button" class="cell" onClick={() => setSafeMode(false)}>
            {t("appearance.safe_leave")}
          </button>
        </Show>
      </div>
    </section>
  );
}

async function resetDevice() {
  if (!(await confirmAction(t("appearance.device_reset_confirm"), t("appearance.device_reset")))) return;
  clearDevice();
  try {
    sessionStorage.clear();
    if (typeof caches !== "undefined") for (const key of await caches.keys()) await caches.delete(key);
  } catch {
    // Reload anyway.
  }
  location.reload();
}

export function Appearance() {
  return (
    <div class="appearance">
      <section class="settings-section" aria-labelledby="look-h">
        <h2 id="look-h">
          {t("appearance.look")}
          <SyncState />
        </h2>
        <Choice
          label={t("settings.language")}
          value={locale()}
          onChange={setLocale}
          options={LOCALES.map((l) => ({ value: l.id, label: l.name }))}
        />
        <Choice<Theme>
          label={t("settings.theme")}
          hint={t("appearance.device_only")}
          value={theme()}
          onChange={setTheme}
          options={[
            { value: "system", label: t("settings.theme_system") },
            { value: "light", label: t("settings.theme_light") },
            { value: "dark", label: t("settings.theme_dark") },
          ]}
        />
        <AccentSetting />
        <Choice<number>
          label={t("appearance.ui_size")}
          value={UI_SCALES.find((s) => Math.abs(s - uiScale()) < 0.01) ?? 1}
          onChange={setUiScale}
          options={UI_SCALES.map((s) => ({
            value: s,
            label: t(`appearance.size_${Math.round(s * 100)}` as Key),
          }))}
        />
        <FontSetting
          label={t("appearance.ui_font")}
          defaultLabel={t("appearance.font_default")}
          placeholder={t("appearance.ui_font_placeholder")}
          customDefault="Helvetica Neue"
          value={uiFont()}
          onChange={setUiFont}
        />
        <Choice<DateFormat>
          label={t("appearance.date_format")}
          value={dateFormat()}
          onChange={setDateFormat}
          options={[
            { value: "", label: t("appearance.date_relative") },
            { value: "ymd", label: "2026-11-25" },
            { value: "dmy", label: "25/11/2026" },
            { value: "mdy", label: "11/25/2026" },
          ]}
        />
      </section>

      <section class="settings-section" aria-labelledby="layout-h">
        <h2 id="layout-h">{t("appearance.layout_section")}</h2>
        <Choice<Layout>
          label={t("settings.layout")}
          hint={t("appearance.device_only")}
          value={layout()}
          onChange={setLayout}
          options={[
            { value: "auto", label: t("settings.layout_auto") },
            { value: "three", label: t("settings.layout_three") },
            { value: "wide", label: t("settings.layout_wide") },
          ]}
        />
        <Choice<Side>
          label={t("settings.sidebar_side")}
          {...(isPhone() ? { hint: t("appearance.phone_only") } : {})}
          value={sidebarSide()}
          onChange={setSidebarSide}
          options={[
            { value: "left", label: t("settings.side_left") },
            { value: "right", label: t("settings.side_right") },
          ]}
        />
        <SwitchRow
          label={t("appearance.reduce_motion")}
          hint={t("appearance.reduce_motion_hint")}
          checked={reduceMotion()}
          onChange={setReduceMotion}
        />
        <SwitchRow
          label={t("appearance.pixel_dissolve")}
          hint={t("appearance.pixel_dissolve_hint")}
          checked={pixelDissolve()}
          onChange={setPixelDissolve}
        />
        <SwitchRow label={t("appearance.pointer")} checked={pointerCursor()} onChange={setPointerCursor} />
        <SwitchRow label={t("appearance.dim_dialogs")} checked={dimDialogs()} onChange={setDimDialogs} />
      </section>

      <section class="settings-section" aria-labelledby="lists-h">
        <h2 id="lists-h">{t("appearance.lists")}</h2>
        <SwitchRow
          label={t("settings.mark_read_on_open")}
          checked={markReadOnOpen()}
          onChange={setMarkReadOnOpen}
        />
        <SwitchRow label={t("appearance.dim_read")} checked={dimRead()} onChange={setDimRead} />
        <TimelineSettings />
        <SwitchRow
          label={t("appearance.thumbnails")}
          checked={showThumbnails()}
          onChange={setShowThumbnails}
        />
        <Show when={showThumbnails()}>
          <Choice<ThumbShape>
            label={t("appearance.thumb_shape")}
            value={thumbShape()}
            onChange={setThumbShape}
            options={[
              { value: "square", label: t("appearance.thumb_square") },
              { value: "original", label: t("appearance.thumb_original") },
            ]}
          />
        </Show>
        <Show when={!isDesktop()}>
          <SwitchRow
            label={t("settings.thumbs_via_server")}
            checked={thumbsViaServer()}
            onChange={setThumbsViaServer}
          />
          <SwitchRow label={t("settings.proxy_images")} checked={proxyImages()} onChange={setProxyImages} />
        </Show>
      </section>

      <section class="settings-section" aria-labelledby="reading-h">
        <h2 id="reading-h">{t("appearance.reading")}</h2>
        <FontSetting
          label={t("appearance.reader_font")}
          defaultLabel={t("appearance.reader_font_default")}
          placeholder={t("appearance.reader_font_placeholder")}
          customDefault="Charter"
          value={readerFont()}
          onChange={setReaderFont}
        />
        <ReaderSizeSetting />
        <Choice<number>
          label={t("appearance.line_height")}
          value={LINE_HEIGHTS.reduce((a, b) =>
            Math.abs(b - readerLineHeight()) < Math.abs(a - readerLineHeight()) ? b : a,
          )}
          onChange={setReaderLineHeight}
          options={LINE_HEIGHTS.map((v, i) => ({
            value: v,
            label: t(
              (
                [
                  "appearance.lh_tight",
                  "appearance.lh_snug",
                  "appearance.lh_normal",
                  "appearance.lh_relaxed",
                  "appearance.lh_loose",
                ] as const
              )[i] ?? "appearance.lh_normal",
            ),
          }))}
        />
        <Choice<ReaderWidth>
          label={t("appearance.width")}
          hint={t("appearance.width_hint")}
          value={readerWidth()}
          onChange={setReaderWidth}
          options={[
            { value: "standard", label: t("appearance.width_standard") },
            { value: "wide", label: t("appearance.width_wide") },
            { value: "wider", label: t("appearance.width_wider") },
            { value: "full", label: t("appearance.width_full") },
          ]}
        />
        <Choice<ReaderColor>
          label={t("appearance.text_color")}
          value={readerColor()}
          onChange={setReaderColor}
          options={[
            { value: "default", label: t("appearance.color_default") },
            { value: "high_contrast", label: t("appearance.color_high_contrast") },
            { value: "soft", label: t("appearance.color_soft") },
            { value: "warm", label: t("appearance.color_warm") },
          ]}
        />
        <div class="reading-preview" aria-hidden="true">
          <div class="article-body">
            <p>{t("appearance.preview_text")}</p>
          </div>
        </div>
        <div class="section-actions">
          <button
            type="button"
            class="cell"
            onClick={() => {
              resetPrefs(READING_PREFS);
              toast({ title: t("appearance.reset_reading_done") });
            }}
          >
            {t("appearance.reset_reading")}
          </button>
        </div>
      </section>

      <ReaderSettings />
      <PlaybackSettings />
      <ReaderToolbarSettings />
      <CategoryTabSettings />
      <SpotlightSettings />
      <CustomCssSettings />

      <section class="settings-section" aria-labelledby="device-h">
        <h2 id="device-h">{t("appearance.device")}</h2>
        <p class="setting-hint device-hint">{t("appearance.device_hint")}</p>
        <div class="section-actions">
          <button type="button" class="cell" onClick={() => void resetDevice()}>
            {t("appearance.device_reset")}
          </button>
        </div>
      </section>
    </div>
  );
}
